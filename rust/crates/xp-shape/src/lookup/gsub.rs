#![forbid(unsafe_code)]
//! GSUB subtables (OT/Layout/GSUB).

use super::{
    iter::{Kind, Sequence},
    ApplyContext,
};
use crate::{
    buffer::{props, MAX_CONTEXT_LENGTH},
    lookup_type::gsub,
    plan::filters::MAX_FEATURE_VALUE,
    table::{coverage_index, Table},
};

impl<'a> ApplyContext<'a> {
    /// Applies a GSUB subtable that is not a context one.
    pub(super) fn substitute(&mut self, kind: u16, st: Table<'a>) -> bool {
        let Some(index) = coverage_index(st.offset16(2), self.buffer.cur().codepoint) else {
            return false;
        };
        let format = st.u16(0);
        if kind == gsub::SINGLE {
            return self.single(st, format, index);
        }
        if format != 1 {
            return false;
        }
        if kind == gsub::REVERSE_CHAIN {
            return self.reverse_chain(st, index);
        }
        // The set (or the sequence) for this glyph.
        let set = if index < u32::from(st.u16(4)) {
            st.offset16(6 + 2 * index)
        } else if kind == gsub::MULTIPLE {
            Table::EMPTY // reads as HarfBuzz's empty Null sequence
        } else {
            return false;
        };
        match kind {
            gsub::MULTIPLE => self.multiple(set),
            gsub::ALTERNATE => self.alternate(set),
            gsub::LIGATURE => self.ligature(set),
            _ => false,
        }
    }

    /// Replaces the glyph at `idx`, without moving on.
    fn replace_in_place(&mut self, glyph: u32) {
        let mut info = self.buffer.cur();
        self.set_glyph(&mut info, glyph, 0);
        self.buffer.info.set(self.buffer.idx, info);
    }

    fn replace(&mut self, glyph: u32) -> bool {
        self.replace_in_place(glyph);
        self.buffer.idx += 1;
        true
    }

    fn single(&mut self, st: Table, format: u16, index: u32) -> bool {
        match format {
            1 => {
                let glyph = self.buffer.cur().codepoint;
                self.replace(glyph.wrapping_add(u32::from(st.u16(4))) & 0xFFFF)
            }
            2 if index < u32::from(st.u16(4)) => self.replace(u32::from(st.u16(6 + 2 * index))),
            _ => false,
        }
    }

    fn multiple(&mut self, sequence: Table) -> bool {
        let count = usize::from(sequence.u16(0));
        if count == 1 {
            return self.replace(u32::from(sequence.u16(2)));
        }
        let at = self.buffer.idx;
        if count == 0 {
            self.buffer.remove_glyph(at);
            return true;
        }
        if !self.buffer.can_grow(count - 1) {
            return false;
        }
        let mut info = self.buffer.cur();
        let class_guess = if info.is_ligature() {
            props::BASE_GLYPH
        } else {
            0
        };
        let attached = info.lig_id() != 0;
        info.glyph_props |= props::MULTIPLIED;
        for (i, at) in (0..count).zip(at..) {
            if !attached {
                info.set_lig_props_for_mark(0, i as u32);
            }
            let glyph = u32::from(sequence.u16(2 + 2 * i as u32));
            self.set_glyph(&mut info, glyph, class_guess);
            let glyphs = &mut self.buffer.info;
            if i == 0 {
                glyphs.set(at, info);
            } else if glyphs.push(info) {
                glyphs.relocate(glyphs.len() - 1, at);
            }
        }
        self.buffer.idx = at + count;
        true
    }

    fn alternate(&mut self, set: Table) -> bool {
        let count = u32::from(set.u16(0));
        if count == 0 {
            return false;
        }
        let mask = self.settings.mask;
        let shift = mask.trailing_zeros();
        let mut alternate = (mask & self.buffer.cur().mask)
            .checked_shr(shift)
            .unwrap_or(0);
        if alternate == u32::from(MAX_FEATURE_VALUE) && self.settings.random {
            // hb_ot_apply_context_t::random_number()
            let state = u64::from(self.buffer.random_state) * 48271 % 2_147_483_647;
            self.buffer.random_state = state as u32;
            alternate = (state as u32).checked_rem(count).unwrap_or(0) + 1;
        }
        if alternate == 0 || alternate > count {
            return false;
        }
        self.replace(u32::from(set.u16(2 * alternate)))
    }

    fn ligature(&mut self, set: Table<'a>) -> bool {
        for i in 0..u32::from(set.u16(0)) {
            let ligature = set.offset16(2 + 2 * i);
            let glyph = u32::from(ligature.u16(0));
            let count = ligature.u16(2);
            if count == 0 || usize::from(count) > MAX_CONTEXT_LENGTH {
                continue;
            }
            if count == 1 {
                return self.replace(glyph);
            }
            let components = Sequence {
                kind: Kind::Glyph,
                table: ligature,
                offset: 4,
            };
            if self.match_input(count, components).is_some() {
                self.ligate_input(usize::from(count), glyph);
                return true;
            }
        }
        false
    }

    fn reverse_chain(&mut self, st: Table<'a>, index: u32) -> bool {
        if self.level != 0 {
            return false; // no chaining to this type
        }
        let backtrack_count = st.u16(4);
        let lookahead_at = 6 + 2 * u32::from(backtrack_count);
        let lookahead_count = st.u16(lookahead_at);
        let glyphs_at = lookahead_at + 2 + 2 * u32::from(lookahead_count);
        if index >= u32::from(st.u16(glyphs_at)) {
            return false;
        }
        let coverages = |offset| Sequence {
            kind: Kind::Coverage,
            table: st,
            offset,
        };
        let end = self.buffer.idx + 1;
        if self.match_backtrack(backtrack_count, coverages(6))
            && self.match_lookahead(lookahead_count, coverages(lookahead_at + 2), end)
        {
            self.replace_in_place(u32::from(st.u16(glyphs_at + 2 + 2 * index)));
            return true;
        }
        false
    }
}
