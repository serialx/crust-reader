#![forbid(unsafe_code)]
//! Context matching: input, backtrack and lookahead sequences, ligation, and the context and
//! chained context lookups (match_input, ligate_input and the (Chain)Context formats in
//! hb-ot-layout-gsubgpos.hh).

use super::{
    iter::{allowed, Kind, Role, Sequence, SkippyIter},
    ApplyContext,
};
use crate::{
    buffer::{gc, props, uprops, GlyphInfo, NestedRule},
    table::{class_of, coverage_index, Table},
};

/// A number of glyphs to match, and the offset of the values for them.
#[derive(Clone, Copy, Default)]
pub(super) struct Part {
    pub count: u16,
    pub values: u32,
}

/// Rule and ChainRule of context formats 1 and 2, and the subtable of format 3.
pub(super) struct Rule<'a> {
    pub table: Table<'a>,
    pub backtrack: Part,
    /// The first input glyph counts, but `values` start at the second: a rule is only looked
    /// at when the first one matched.
    pub input: Part,
    pub lookahead: Part,
    lookup_count: u16,
    records: u32,
}

/// Where a rule's fields start, and whether the input values list the first glyph too.
#[derive(Clone, Copy)]
pub(super) enum Layout {
    /// In a rule set of formats 1 and 2.
    Rule,
    /// The whole subtable of format 3.
    Subtable,
}

impl<'a> Rule<'a> {
    pub fn read(table: Table<'a>, chain: bool, layout: Layout) -> Self {
        let (mut at, unlisted) = match layout {
            Layout::Rule => (0, 1),
            Layout::Subtable => (2, 0),
        };
        let after_input_count = at + 2;
        // A count, then (after the lookup count in an unchained rule) that many values.
        let mut part = |unlisted: u16, gap: u32| {
            let count = table.u16(at);
            let values = at + 2 + gap;
            at = values + 2 * u32::from(count.saturating_sub(unlisted));
            Part { count, values }
        };
        let (backtrack, mut input, lookahead, lookup_count_at);
        if chain {
            backtrack = part(0, 0);
            input = part(unlisted, 0);
            lookahead = part(0, 0);
            lookup_count_at = at;
            at += 2;
        } else {
            lookup_count_at = after_input_count;
            backtrack = Part::default();
            input = part(unlisted, 2);
            lookahead = Part::default();
        }
        input.values += 2 * u32::from(1 - unlisted);
        Self {
            table,
            backtrack,
            input,
            lookahead,
            lookup_count: table.u16(lookup_count_at),
            records: at,
        }
    }
}

/// What the values of each part of a rule stand for.
struct Kinds<'a> {
    backtrack: Kind<'a>,
    input: Kind<'a>,
    lookahead: Kind<'a>,
}

impl<'a> Kinds<'a> {
    fn all(kind: Kind<'a>) -> Self {
        Self {
            backtrack: kind,
            input: kind,
            lookahead: kind,
        }
    }
}

impl<'a> ApplyContext<'a> {
    /// Finds the first rule of a context subtable that matches at `idx`, and leaves its nested
    /// lookups for `apply_nested`.
    pub(super) fn match_context(&mut self, st: Table<'a>, chain: bool) -> bool {
        let glyph = self.buffer.cur().codepoint;
        let format = st.u16(0);
        if format == 3 {
            let rule = Rule::read(st, chain, Layout::Subtable);
            let first = st.offset16(rule.input.values - 2);
            return coverage_index(first, glyph).is_some()
                && self.match_rule(&rule, &Kinds::all(Kind::Coverage));
        }
        let Some(index) = coverage_index(st.offset16(2), glyph) else {
            return false;
        };
        let (index, kinds, sets) = match (format, chain) {
            (1, _) => (index, Kinds::all(Kind::Glyph), 4),
            (2, _) => {
                let class_def = |field| st.offset16(field);
                let (kinds, input, sets);
                if chain {
                    input = class_def(6);
                    kinds = Kinds {
                        backtrack: Kind::Class(class_def(4)),
                        input: Kind::Class(input),
                        lookahead: Kind::Class(class_def(8)),
                    };
                    sets = 10;
                } else {
                    input = class_def(4);
                    kinds = Kinds::all(Kind::Class(input));
                    sets = 6;
                }
                (u32::from(class_of(input, glyph)), kinds, sets)
            }
            _ => return false,
        };
        if index >= u32::from(st.u16(sets)) {
            return false;
        }
        let set = st.offset16(sets + 2 + 2 * index);
        (0..u32::from(set.u16(0))).any(|i| {
            let rule = Rule::read(set.offset16(2 + 2 * i), chain, Layout::Rule);
            self.match_rule(&rule, &kinds)
        })
    }

    fn match_rule(&mut self, rule: &Rule<'a>, kinds: &Kinds<'a>) -> bool {
        let sequence = |kind, part: Part| Sequence {
            kind,
            table: rule.table,
            offset: part.values,
        };
        let input = sequence(kinds.input, rule.input);
        let Some(end) = self.match_input(rule.input.count, input) else {
            return false;
        };
        let lookahead = sequence(kinds.lookahead, rule.lookahead);
        let backtrack = sequence(kinds.backtrack, rule.backtrack);
        if !self.match_lookahead(rule.lookahead.count, lookahead, end)
            || !self.match_backtrack(rule.backtrack.count, backtrack)
        {
            return false;
        }
        // Every subtable view ends where its table ends.
        let start = self
            .face
            .layout(self.table)
            .len()
            .wrapping_sub(rule.table.len());
        if let Some(nested) = self.buffer.nested.get_mut(self.level) {
            *nested = NestedRule {
                records: start.wrapping_add(rule.records),
                end: end as i32,
                count: rule.input.count,
                lookup_count: rule.lookup_count,
                ..NestedRule::default()
            };
        }
        true
    }

    /// match_input(): the glyph at `idx` and `count - 1` more that match `rest`. Stores their
    /// positions and returns where the match ends.
    pub(super) fn match_input(&mut self, count: u16, rest: Sequence<'a>) -> Option<usize> {
        let at = self.buffer.idx;
        let mut it = SkippyIter::new(self, Role::Input, at, Some(rest));
        let glyphs = &*self.buffer.info;
        let first = glyphs.get(at)?;
        let (first_id, first_comp) = (first.lig_id(), first.lig_comp());
        // The rest must not sit on another component of the ligature that `first` sits on,
        // unless the lookup ignores that ligature.
        let mut ligature_ignored = None;

        let positions = self.buffer.match_stack.get_mut(self.level)?;
        let mut positions = positions.get_mut(..usize::from(count))?.iter_mut();
        if let Some(position) = positions.next() {
            *position = at as u16;
        }
        for position in positions {
            let info = it.next(glyphs)?;
            *position = it.idx as u16;
            let (id, comp) = (info.lig_id(), info.lig_comp());
            if first_id != 0 && first_comp != 0 {
                if (id, comp) != (first_id, first_comp)
                    && !*ligature_ignored.get_or_insert_with(|| {
                        ligature_of(glyphs, at, first_id)
                            .is_some_and(|base| !allowed(self.face, base, self.lookup_props))
                    })
                {
                    return None;
                }
            } else if id != 0 && comp != 0 && id != first_id {
                return None;
            }
        }
        Some(it.idx + 1)
    }

    pub(super) fn match_backtrack(&mut self, count: u16, values: Sequence<'a>) -> bool {
        if count == 0 {
            return true;
        }
        let mut it = SkippyIter::new(self, Role::Context, self.buffer.idx, Some(values));
        (0..count).all(|_| it.prev(&self.buffer.info).is_some())
    }

    /// `end` is the position after the input, at least 1.
    pub(super) fn match_lookahead(&mut self, count: u16, values: Sequence<'a>, end: usize) -> bool {
        if count == 0 {
            return true;
        }
        let mut it = SkippyIter::new(self, Role::Context, end.wrapping_sub(1), Some(values));
        (0..count).all(|_| it.next(&self.buffer.info).is_some())
    }

    /// Position `i` of the match at this level.
    fn matched(&self, i: usize) -> usize {
        self.buffer
            .match_stack
            .get(self.level)
            .and_then(|positions| positions.get(i))
            .map_or(0, |&position| usize::from(position))
    }

    /// ligate_input(), editing the glyph array in place: the ligature replaces the first of the
    /// `count` matched components, glyphs skipped between components stay, the other
    /// components are removed.
    pub(super) fn ligate_input(&mut self, count: usize, lig_glyph: u32) {
        let mut ligature = self.buffer.cur();
        let mut all_marks = true;
        let mut components = ligature.lig_num_comps();
        for i in 1..count {
            let info = self.buffer.info.at(self.matched(i));
            all_marks &= info.is_mark();
            components += info.lig_num_comps_in_ligation();
        }
        let is_mark_ligature = all_marks && ligature.is_mark();
        let is_ligature = !is_mark_ligature && !(all_marks && ligature.is_base_glyph());

        let (mut class_guess, mut lig_id) = (0, 0);
        let mut last_id = ligature.lig_id();
        let mut last_comps = ligature.lig_num_comps();
        let mut comps_so_far = last_comps;
        if is_ligature {
            class_guess = props::LIGATURE;
            lig_id = self.buffer.allocate_lig_id();
            ligature.set_lig_props_for_ligature(lig_id, components);
            if ligature.gen_cat() == gc::NON_SPACING_MARK {
                ligature.unicode_props =
                    u16::from(gc::OTHER_LETTER) | ligature.unicode_props & 0xFF & !uprops::GEN_CAT;
            }
        }
        // Only the last of ligation and multiplication counts.
        ligature.glyph_props = ligature.glyph_props & !props::MULTIPLIED | props::LIGATED;
        self.set_glyph(&mut ligature, lig_glyph, class_guess);

        let buffer = &mut *self.buffer;
        buffer.info.set(buffer.idx, ligature);
        buffer.idx += 1;
        // The new component of a mark that sat on component `comp` of the last component.
        let moved = |comp: u32, comps_so_far: u32, last_comps: u32| {
            comps_so_far.wrapping_sub(last_comps) + comp.min(last_comps)
        };
        for i in 1..count {
            let target = self.matched(i).wrapping_sub(i - 1);
            let buffer = &mut *self.buffer;
            while buffer.idx < target {
                if let Some(info) = buffer.info.get_mut(buffer.idx).filter(|_| is_ligature) {
                    let comp = match info.lig_comp() {
                        0 => last_comps,
                        comp => comp,
                    };
                    info.set_lig_props_for_mark(lig_id, moved(comp, comps_so_far, last_comps));
                }
                buffer.idx += 1;
            }
            let component = buffer.cur();
            last_id = component.lig_id();
            last_comps = component.lig_num_comps_in_ligation();
            comps_so_far += last_comps;
            buffer.remove_glyph(buffer.idx);
        }

        if is_mark_ligature || last_id == 0 {
            return;
        }
        // Marks that sat on the last component.
        let buffer = &mut *self.buffer;
        for info in buffer.info.get_mut(buffer.idx..).unwrap_or_default() {
            let comp = info.lig_comp();
            if info.lig_id() != last_id || comp == 0 {
                break;
            }
            info.set_lig_props_for_mark(lig_id, moved(comp, comps_so_far, last_comps));
        }
    }
}

/// The ligature `id` that the glyph at `at` sits on.
fn ligature_of(glyphs: &[GlyphInfo], at: usize, id: u8) -> Option<&GlyphInfo> {
    let before = glyphs.get(..at)?.iter().rev();
    before
        .take_while(|info| info.lig_id() == id)
        .find(|info| info.lig_comp() == 0)
}
