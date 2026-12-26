#![forbid(unsafe_code)]
//! Applying GSUB and GPOS lookups (`OtLayout`, `OtContext`, `OtGsub`, `OtGpos`).
//!
//! The matching rules (which glyphs a lookup skips, how ligatures track their components, how
//! marks find their base, how nested lookups shift match positions) follow HarfBuzz's
//! hb-ot-layout-gsubgpos.hh and OT/Layout/{GSUB,GPOS} closely, so shaping output is identical.
//! Comments name the HarfBuzz function that each part mirrors.

mod context;
mod gpos;
mod gsub;
mod iter;
mod would;

pub use gpos::propagate_attachment_offsets;
pub use would::would_substitute;

use crate::{
    buffer::{props, Buffer, GlyphInfo, NestedRule, MAX_NESTING_LEVEL},
    digest::record_may_have,
    face::{lookup_props, subtable, subtable_count, Face, Scale},
    lookup_type::{
        gpos as gpos_type, gsub as gsub_type, resolve_extension, Gpos, Gsub, LayoutTable,
    },
    plan::filters::LookupSettings,
    table::Table,
};
use iter::allowed;

/// What a lookup did at one position.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Outcome {
    NotApplied,
    Applied,
    /// A context rule matched. Its nested lookups wait in `Buffer::nested`.
    RuleMatched,
}

/// hb_ot_apply_context_t: one planned lookup being applied to the buffer.
struct ApplyContext<'a> {
    face: &'a Face<'a>,
    scale: &'a Scale,
    buffer: &'a mut Buffer,
    settings: &'a LookupSettings<'a>,
    table: LayoutTable,
    has_glyph_classes: bool,
    /// Of the lookup being applied, which may be a nested one.
    lookup_props: u32,
    /// Nesting level of that lookup: its row in `Buffer::match_stack` and `Buffer::nested`.
    level: usize,
    /// Mark attachment's memo of the last base found (last_base, last_base_until).
    last_base: Option<usize>,
    last_base_until: usize,
}

/// Applies one GSUB or GPOS lookup across the buffer. GPOS requires a position for each glyph.
pub fn apply_lookup(
    face: &Face,
    scale: &Scale,
    buffer: &mut Buffer,
    table: LayoutTable,
    lookup_index: u16,
    settings: &LookupSettings,
) {
    if buffer.is_empty() || settings.mask == 0 {
        return;
    }
    let lookup = face.lookup(table, u32::from(lookup_index));
    if lookup.is_empty() {
        return;
    }
    let top_props = face.sanitize_lookup_props(lookup_props(lookup));
    // Glyphs the lookup may start at: in its digest, selected by its mask, and not ignored by
    // its flags.
    let starts_at = |glyph: &GlyphInfo| {
        settings
            .digest
            .as_ref()
            .is_none_or(|digest| digest.may_have(glyph.codepoint))
            && glyph.mask & settings.mask != 0
            && allowed(face, glyph, top_props)
    };
    let mut c = ApplyContext {
        face,
        scale,
        buffer,
        settings,
        table,
        has_glyph_classes: face.has_glyph_classes(),
        lookup_props: top_props,
        level: 0,
        last_base: None,
        last_base_until: 0,
    };

    if table == Gsub && is_reverse(lookup) {
        // In place, from the end; the loop, not the lookup, moves idx.
        for idx in (0..c.buffer.len()).rev() {
            c.buffer.idx = idx;
            if starts_at(&c.buffer.cur()) {
                c.apply_at(lookup);
            }
        }
        c.buffer.idx = usize::MAX; // where the C++ loop ends; nothing reads it
        return;
    }

    c.buffer.idx = 0;
    while c.buffer.successful {
        let (idx, len) = (c.buffer.idx, c.buffer.len());
        let Some(rest) = c.buffer.info.get(idx..) else {
            break;
        };
        let Some(skipped) = rest.iter().position(starts_at) else {
            c.buffer.idx = len;
            break;
        };
        let idx = idx + skipped;
        c.buffer.idx = idx;
        // An applied subtable moves past its glyphs; one that leaves the buffer as it was
        // would apply again forever.
        if !c.apply_at(lookup) || (c.buffer.idx == idx && c.buffer.len() == len) {
            c.buffer.idx += 1;
        }
    }
}

fn is_reverse(lookup: Table) -> bool {
    let (kind, _) = resolve_extension(Gsub, lookup.u16(0), subtable(lookup, 0));
    kind == gsub_type::REVERSE_CHAIN
}

impl<'a> ApplyContext<'a> {
    /// Applies the top-level lookup at `idx`, then the nested lookups of the rules it matches.
    fn apply_at(&mut self, lookup: Table<'a>) -> bool {
        match self.apply_subtables(lookup, self.settings.subtable_digests) {
            Outcome::NotApplied => false,
            Outcome::Applied => true,
            Outcome::RuleMatched => {
                self.apply_nested();
                true
            }
        }
    }

    /// Tries each subtable at `idx`; `digests` skips the ones that cannot start there.
    fn apply_subtables(&mut self, lookup: Table<'a>, digests: Option<&[u8]>) -> Outcome {
        let kind = lookup.u16(0);
        let glyph = self.buffer.cur().codepoint;
        for i in 0..subtable_count(lookup) {
            if digests.is_some_and(|digests| !record_may_have(digests, usize::from(i), glyph)) {
                continue;
            }
            let outcome = self.apply_subtable(kind, subtable(lookup, i));
            if outcome != Outcome::NotApplied {
                return outcome;
            }
        }
        Outcome::NotApplied
    }

    fn apply_subtable(&mut self, kind: u16, subtable: Table<'a>) -> Outcome {
        let (kind, st) = resolve_extension(self.table, kind, subtable);
        if st.is_empty() {
            return Outcome::NotApplied;
        }
        let (applied, outcome) = match (self.table, kind) {
            (Gsub, gsub_type::CONTEXT) | (Gpos, gpos_type::CONTEXT) => {
                (self.match_context(st, false), Outcome::RuleMatched)
            }
            (Gsub, gsub_type::CHAIN) | (Gpos, gpos_type::CHAIN) => {
                (self.match_context(st, true), Outcome::RuleMatched)
            }
            (Gsub, _) => (self.substitute(kind, st), Outcome::Applied),
            (Gpos, _) => (self.position(kind, st), Outcome::Applied),
        };
        if applied {
            outcome
        } else {
            Outcome::NotApplied
        }
    }

    /// apply_lookup() and dispatch_recurse_func(): runs the nested lookups of the rule that
    /// matched at level 0, and those of the rules that they match in turn. HarfBuzz and the C++
    /// shaper recurse here. But nothing is left to do for a rule once its nested lookups ran,
    /// so what one level has to remember fits a `NestedRule`.
    fn apply_nested(&mut self) {
        loop {
            let outcome = match self.next_nested() {
                Some(lookup) => {
                    // Applies once, at idx, with its own flags and match positions, and without
                    // the mask and glyph property check that the top-level loop makes.
                    self.level += 1;
                    self.lookup_props = self.face.sanitize_lookup_props(lookup_props(lookup));
                    self.apply_subtables(lookup, None)
                }
                None => {
                    self.buffer.idx = usize::try_from(self.rule().end).unwrap_or(0);
                    if self.level == 0 {
                        return;
                    }
                    Outcome::Applied
                }
            };
            if outcome == Outcome::RuleMatched {
                continue; // first the nested lookups of that rule, one level down
            }
            // The nested lookup is done: back to the rule that asked for it.
            self.level = self.level.saturating_sub(1);
            self.lookup_props = self.rule().saved_props;
            if outcome == Outcome::Applied {
                self.shift_positions();
            }
        }
    }

    /// The rule that this level is running.
    fn rule(&self) -> NestedRule {
        self.buffer
            .nested
            .get(self.level)
            .copied()
            .unwrap_or_default()
    }

    /// Moves `idx` to where the next nested lookup of this level's rule applies. `None` when the
    /// rule has no more, or when the run may do no more.
    fn next_nested(&mut self) -> Option<Table<'a>> {
        let len = self.buffer.len();
        let records = self.face.layout(self.table);
        let rule = self.buffer.nested.get_mut(self.level)?;
        let positions = self.buffer.match_stack.get(self.level)?;
        while rule.next < rule.lookup_count && self.buffer.successful {
            let record = rule.records.wrapping_add(4 * u32::from(rule.next));
            rule.next += 1;
            rule.idx = records.u16(record);
            if rule.idx >= rule.count {
                continue;
            }
            let at = usize::from(*positions.get(usize::from(rule.idx))?);
            if at >= len {
                continue;
            }
            self.buffer.idx = at;
            if self.buffer.max_ops <= 0 {
                return None;
            }
            if self.level == MAX_NESTING_LEVEL {
                self.buffer.nested_too_deep = true;
                self.buffer.successful = false;
                return None;
            }
            self.buffer.max_ops -= 1;
            let index = records.u16(record.wrapping_add(2));
            let lookup = self.face.lookup(self.table, u32::from(index));
            if !lookup.is_empty() {
                rule.original_length = len as u32;
                rule.saved_props = self.lookup_props;
                return Some(lookup);
            }
        }
        None
    }

    /// Shifts the later match positions of this level's rule after a nested lookup grew or
    /// shrank the glyph string.
    fn shift_positions(&mut self) {
        let len = self.buffer.len() as i32;
        let (Some(rule), Some(positions)) = (
            self.buffer.nested.get_mut(self.level),
            self.buffer.match_stack.get_mut(self.level),
        ) else {
            return;
        };
        let mut delta = len.wrapping_sub(rule.original_length as i32);
        if delta == 0 {
            return;
        }
        let idx = usize::from(rule.idx);
        let at = positions.get(idx).copied().unwrap_or_default();
        rule.end = rule.end.wrapping_add(delta);
        if rule.end < i32::from(at) {
            delta = delta.wrapping_add(i32::from(at).wrapping_sub(rule.end));
            rule.end = i32::from(at);
        }
        // The positions after `idx`: `delta` new ones, or as many fewer, then the old ones moved.
        let count = usize::from(rule.count);
        let first = idx + 1;
        let kept;
        let new_count;
        if delta > 0 {
            new_count = count.saturating_add(delta as usize);
            if new_count > positions.len() {
                rule.next = rule.lookup_count; // no room to track them: the rule ends here
                return;
            }
            kept = first + delta as usize;
            for i in (first..count).rev() {
                let position = positions.get(i).copied().unwrap_or_default();
                if let Some(slot) = positions.get_mut(i + delta as usize) {
                    *slot = position.wrapping_add(delta as u16);
                }
            }
        } else {
            let removed = (delta.unsigned_abs() as usize).min(count.saturating_sub(first));
            new_count = count - removed;
            kept = first;
            for i in first..new_count {
                let position = positions.get(i + removed).copied().unwrap_or_default();
                if let Some(slot) = positions.get_mut(i) {
                    *slot = position.wrapping_sub(removed as u16);
                }
            }
        }
        rule.count = new_count as u16;
        let mut position = at;
        for slot in positions.get_mut(first..kept).unwrap_or_default() {
            position = position.wrapping_add(1);
            *slot = position;
        }
    }

    /// Makes `glyph` the glyph ID of `info` and sets its properties (_set_glyph_class()).
    /// `class_guess` is its class in a font without GDEF classes; 0 keeps the old one.
    fn set_glyph(&mut self, info: &mut GlyphInfo, glyph: u32, class_guess: u16) {
        self.buffer.digest.add(glyph);
        info.codepoint = glyph;
        info.glyph_props |= props::SUBSTITUTED;
        let class = if self.has_glyph_classes {
            self.face.glyph_props(glyph)
        } else if class_guess != 0 {
            class_guess
        } else {
            return;
        };
        info.glyph_props = info.glyph_props & props::PRESERVE | class;
    }
}
