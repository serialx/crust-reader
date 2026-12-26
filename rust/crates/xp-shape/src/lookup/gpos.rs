#![forbid(unsafe_code)]
//! GPOS subtables (OT/Layout/GPOS): value records, anchors and device tables, pair adjustment,
//! cursive and mark attachment, and the final joining of attachment offsets.

use super::{
    iter::{Role, SkippyIter, Verdict},
    ApplyContext,
};
use crate::{
    buffer::{Buffer, GlyphInfo, GlyphPosition, ATTACH_TYPE_CURSIVE, ATTACH_TYPE_MARK},
    face::Scale,
    lookup_type::{gpos, lookup_flag},
    table::{class_of, coverage_index, search, Table},
};

/// Links followed through chains of attached glyphs (HarfBuzz uses its nesting limit, 64, for
/// these too).
const MAX_ATTACH_DEPTH: usize = 64;

/// HarfBuzz's roundf(): floor(x + 0.5), so halves round up (-12.5 -> -12).
fn round(x: f32) -> i32 {
    let x = x + 0.5;
    let whole = x as i32; // towards zero
    if whole as f32 > x {
        whole.saturating_sub(1)
    } else {
        whole
    }
}

// Value record fields, in the order they are stored.
const X_PLACEMENT: u16 = 0x0001;
const Y_PLACEMENT: u16 = 0x0002;
const X_ADVANCE: u16 = 0x0004;
const Y_ADVANCE: u16 = 0x0008;
const X_PLACEMENT_DEVICE: u16 = 0x0010;
const Y_PLACEMENT_DEVICE: u16 = 0x0020;
const X_ADVANCE_DEVICE: u16 = 0x0040;
const DEVICES: u16 = 0x00F0;

fn value_bytes(format: u16) -> u32 {
    2 * format.count_ones()
}

/// Device table correction in scaled units (hinting deltas only: variation indices contribute
/// nothing without variation coordinates).
fn device_delta(device: Table, ppem: u32, scale: i32) -> i32 {
    let format = u32::from(device.u16(4));
    let (start, end) = (u32::from(device.u16(0)), u32::from(device.u16(2)));
    if ppem == 0 || !matches!(format, 1..=3) || ppem < start || ppem > end {
        return 0;
    }
    // Deltas of 2, 4 or 8 bits, packed into words from the high end.
    let size = ppem - start;
    let per_word = 4 - format;
    let word = u32::from(device.u16(6 + 2 * (size >> per_word)));
    let bits = 1 << format;
    let in_word = size & ((1 << per_word) - 1);
    let shifted = word >> (16 - (in_word + 1) * bits);
    let sign = 1 << (bits - 1);
    let delta = ((shifted & (2 * sign - 1)) ^ sign) as i32 - sign as i32;
    (i64::from(delta) * i64::from(scale))
        .checked_div(i64::from(ppem))
        .unwrap_or(0) as i32
}

/// ValueFormat::apply_value() for horizontal text. `at` is the record in `table`, which device
/// offsets are relative to.
fn apply_value(s: &Scale, pos: &mut GlyphPosition, format: u16, table: Table, at: u32) {
    let mut at = at;
    let mut next = |field| {
        if format & field == 0 {
            return None;
        }
        let value = table.u16(at);
        at = at.wrapping_add(2);
        Some(value)
    };
    let design = |value: u16| i32::from(value as i16);
    let add = |to: &mut i32, value| *to = to.saturating_add(value);
    if let Some(value) = next(X_PLACEMENT) {
        add(&mut pos.x_offset, s.em_scale_x(design(value)));
    }
    if let Some(value) = next(Y_PLACEMENT) {
        add(&mut pos.y_offset, s.em_scale_y(design(value)));
    }
    if let Some(value) = next(X_ADVANCE) {
        add(&mut pos.x_advance, s.em_scale_x(design(value)));
    }
    if format & DEVICES == 0 {
        return;
    }
    next(Y_ADVANCE);
    let device = |value: u16| table.at(u32::from(value));
    if let Some(value) = next(X_PLACEMENT_DEVICE) {
        add(
            &mut pos.x_offset,
            device_delta(device(value), s.x_ppem, s.x_scale),
        );
    }
    if let Some(value) = next(Y_PLACEMENT_DEVICE) {
        add(
            &mut pos.y_offset,
            device_delta(device(value), s.y_ppem, s.y_scale),
        );
    }
    if let Some(value) = next(X_ADVANCE_DEVICE) {
        add(
            &mut pos.x_advance,
            device_delta(device(value), s.x_ppem, s.x_scale),
        );
    }
}

fn anchor_point(s: &Scale, anchor: Table) -> (f32, f32) {
    let format = anchor.u16(0);
    if !matches!(format, 1..=3) {
        return (0.0, 0.0);
    }
    // The contour points of format 2 need hinting, which is not done.
    let mut x = s.em_fscale_x(i32::from(anchor.s16(2)));
    let mut y = s.em_fscale_y(i32::from(anchor.s16(4)));
    if format == 3 {
        if s.x_ppem != 0 {
            x += device_delta(anchor.offset16(6), s.x_ppem, s.x_scale) as f32;
        }
        if s.y_ppem != 0 {
            y += device_delta(anchor.offset16(8), s.y_ppem, s.y_scale) as f32;
        }
    }
    (x, y)
}

impl<'a> ApplyContext<'a> {
    /// Applies a GPOS subtable that is not a context one.
    pub(super) fn position(&mut self, kind: u16, st: Table<'a>) -> bool {
        let glyph = self.buffer.cur().codepoint;
        let Some(index) = coverage_index(st.offset16(2), glyph) else {
            return false;
        };
        let format = st.u16(0);
        match kind {
            gpos::SINGLE => self.single_pos(st, format, index),
            gpos::PAIR => self.pair_pos(st, format, index),
            _ if format != 1 => false,
            gpos::CURSIVE => self.cursive_pos(st, index),
            gpos::MARK_BASE => self.mark_base_pos(st, index),
            gpos::MARK_LIG => self.mark_lig_pos(st, index),
            gpos::MARK_MARK => self.mark_mark_pos(st, index),
            _ => false,
        }
    }

    fn adjust(&mut self, i: usize, format: u16, table: Table, at: u32) {
        if let Some(pos) = self.buffer.pos.get_mut(i).filter(|_| format != 0) {
            apply_value(self.scale, pos, format, table, at);
        }
    }

    fn single_pos(&mut self, st: Table, format: u16, index: u32) -> bool {
        let value_format = st.u16(4);
        let at = match format {
            1 => 6,
            2 if index < u32::from(st.u16(6)) => 8 + value_bytes(value_format) * index,
            _ => return false,
        };
        self.adjust(self.buffer.idx, value_format, st, at);
        self.buffer.idx += 1;
        true
    }

    fn pair_pos(&mut self, st: Table, format: u16, index: u32) -> bool {
        let first = self.buffer.idx;
        let mut it = SkippyIter::new(self, Role::Input, first, None);
        let Some(info) = it.next(&self.buffer.info) else {
            return false;
        };
        let (glyph, second) = (info.codepoint, it.idx);
        let (format1, format2) = (st.u16(4), st.u16(6));
        let (len1, len2) = (value_bytes(format1), value_bytes(format2));
        let (table, at) = match format {
            1 => {
                if index >= u32::from(st.u16(8)) {
                    return false;
                }
                let set = st.offset16(10 + 2 * index);
                let record = |mid| 2 + (2 + len1 + len2) * mid;
                let order = |mid| glyph.cmp(&u32::from(set.u16(record(mid))));
                match search(u32::from(set.u16(0)), order) {
                    Some(found) => (set, record(found) + 2),
                    None => return false,
                }
            }
            2 => {
                let class1 = u32::from(class_of(st.offset16(8), self.buffer.cur().codepoint));
                let class2 = u32::from(class_of(st.offset16(10), glyph));
                let (count1, count2) = (u32::from(st.u16(12)), u32::from(st.u16(14)));
                if class1 >= count1 || class2 >= count2 {
                    return false;
                }
                // At most 65534 * 65535 + 65534, which fits. The offset may wrap, as in C++.
                let record = class1 * count2 + class2;
                (st, (len1 + len2).wrapping_mul(record).wrapping_add(16))
            }
            _ => return false,
        };
        self.adjust(first, format1, table, at);
        self.adjust(second, format2, table, at.wrapping_add(len1));
        self.buffer.idx = second + usize::from(len2 != 0);
        true
    }

    fn cursive_pos(&mut self, st: Table, index: u32) -> bool {
        let anchor = |index: u32, which: u32| {
            if index < u32::from(st.u16(4)) {
                st.offset16(6 + 4 * index + 2 * which)
            } else {
                Table::EMPTY
            }
        };
        let entry = anchor(index, 0);
        if entry.is_empty() {
            return false;
        }
        let j = self.buffer.idx;
        let mut it = SkippyIter::new(self, Role::Input, j, None);
        let Some(before) = it.prev(&self.buffer.info) else {
            return false;
        };
        let i = it.idx;
        let exit = match coverage_index(st.offset16(2), before.codepoint) {
            Some(index) => anchor(index, 1),
            None => return false,
        };
        if exit.is_empty() {
            return false;
        }

        let (exit_x, exit_y) = anchor_point(self.scale, exit);
        let (entry_x, entry_y) = anchor_point(self.scale, entry);
        self.buffer.idx += 1;
        let positions = &mut *self.buffer.pos;
        if let Some(pos) = positions.get_mut(i) {
            pos.x_advance = round(exit_x).saturating_add(pos.x_offset);
        }
        if let Some(pos) = positions.get_mut(j) {
            let d = round(entry_x).saturating_add(pos.x_offset);
            pos.x_advance = pos.x_advance.saturating_sub(d);
            pos.x_offset = pos.x_offset.saturating_sub(d);
        }
        let y_offset = round(entry_y - exit_y);
        let (child, parent, y_offset) = if self.lookup_props & lookup_flag::RIGHT_TO_LEFT != 0 {
            (i, j, y_offset)
        } else {
            (j, i, y_offset.wrapping_neg())
        };
        reverse_cursive_minor_offset(positions, child, parent);
        let Ok(chain) = i16::try_from(parent as i32 - child as i32) else {
            return true;
        };
        if let Some(pos) = positions.get_mut(child) {
            pos.attach_chain = chain;
            pos.attach_type = ATTACH_TYPE_CURSIVE;
            pos.y_offset = y_offset;
        }
        if let Some(pos) = positions.get_mut(parent) {
            if i32::from(pos.attach_chain) == -i32::from(chain) {
                pos.attach_chain = 0;
                pos.y_offset = 0;
            }
        }
        self.buffer.has_gpos_attachment = true;
        true
    }

    /// MarkArray::apply(): attaches the current mark to the glyph at `glyph_pos`. `anchors` is
    /// the AnchorMatrix (base, ligature component or mark2 array), and `row` the row in it.
    fn attach_mark(
        &mut self,
        st: Table,
        mark_index: u32,
        row: u32,
        anchors: Table,
        glyph_pos: usize,
    ) -> bool {
        let class_count = u32::from(st.u16(6));
        let marks = st.offset16(8);
        // A mark index past the array reads as a Null record: class 0, no anchor.
        let (mark_class, mark_anchor) = if mark_index < u32::from(marks.u16(0)) {
            let record = 2 + 4 * mark_index;
            (u32::from(marks.u16(record)), marks.offset16(record + 2))
        } else {
            (0, Table::EMPTY)
        };
        if row >= u32::from(anchors.u16(0)) || mark_class >= class_count {
            return false;
        }
        let cell = row * class_count + mark_class;
        let anchor_offset = u32::from(anchors.u16(cell.wrapping_mul(2).wrapping_add(2)));
        if anchor_offset == 0 {
            return false;
        }
        let (mark_x, mark_y) = anchor_point(self.scale, mark_anchor);
        let (base_x, base_y) = anchor_point(self.scale, anchors.at(anchor_offset));
        let base_offset = cross_offset(&self.buffer.pos, glyph_pos);
        let idx = self.buffer.idx;
        self.buffer.idx += 1;
        let Some(mark) = self.buffer.pos.get_mut(idx) else {
            return true;
        };
        let Ok(chain) = i16::try_from(glyph_pos as i32 - idx as i32) else {
            mark.attach_chain = 0;
            return true;
        };
        mark.attach_chain = chain;
        mark.attach_type = ATTACH_TYPE_MARK;
        mark.x_offset = round(base_x - mark_x);
        mark.y_offset = round(base_y - mark_y).saturating_add(base_offset);
        self.buffer.has_gpos_attachment = true;
        true
    }

    /// The last non-mark glyph before the current one that `accept` takes, with the memo that
    /// HarfBuzz keeps (last_base, last_base_until), and its index in `coverage`.
    fn find_base(
        &mut self,
        coverage: Table,
        accept: fn(&[GlyphInfo], usize) -> bool,
    ) -> Option<(usize, u32)> {
        let idx = self.buffer.idx;
        let mut it = SkippyIter::new(self, Role::Input, idx, None);
        it.lookup_props = lookup_flag::IGNORE_MARKS;
        if self.last_base_until > idx {
            self.last_base_until = 0;
            self.last_base = None;
        }
        let glyphs = &*self.buffer.info;
        let covered = |j: usize| coverage_index(coverage, glyphs.get(j)?.codepoint);
        let found = (self.last_base_until..idx).rev().find(|&j| {
            glyphs
                .get(j)
                .is_some_and(|info| it.test(info) == Verdict::Match)
                && (accept(glyphs, j) || covered(j).is_some())
        });
        self.last_base = found.or(self.last_base);
        self.last_base_until = idx;
        let base = self.last_base?;
        Some((base, covered(base)?))
    }

    fn mark_base_pos(&mut self, st: Table, mark_index: u32) -> bool {
        let Some((base, index)) = self.find_base(st.offset16(4), accept_base) else {
            return false;
        };
        self.attach_mark(st, mark_index, index, st.offset16(10), base)
    }

    fn mark_lig_pos(&mut self, st: Table, mark_index: u32) -> bool {
        let Some((base, index)) = self.find_base(st.offset16(4), accept_ligature) else {
            return false;
        };
        let ligatures = st.offset16(10);
        if index >= u32::from(ligatures.u16(0)) {
            return false;
        }
        let ligature = ligatures.offset16(2 + 2 * index);
        let components = u32::from(ligature.u16(0));
        if components == 0 {
            return false;
        }
        // The component that the mark sits on, or else the last one.
        let mark = self.buffer.cur();
        let lig_id = self.buffer.info.at(base).lig_id();
        let component = match mark.lig_comp() {
            comp if comp > 0 && lig_id != 0 && lig_id == mark.lig_id() => components.min(comp),
            _ => components,
        };
        self.attach_mark(st, mark_index, component - 1, ligature, base)
    }

    fn mark_mark_pos(&mut self, st: Table, mark_index: u32) -> bool {
        let mut it = SkippyIter::new(self, Role::Input, self.buffer.idx, None);
        it.lookup_props &= !lookup_flag::IGNORE_FLAGS;
        let Some(below) = it.prev(&self.buffer.info) else {
            return false;
        };
        let mark = self.buffer.cur();
        let (id1, id2) = (mark.lig_id(), below.lig_id());
        let (comp1, comp2) = (mark.lig_comp(), below.lig_comp());
        // Both on the same base or component, or one of them is itself a ligature.
        let together = if id1 == id2 {
            id1 == 0 || comp1 == comp2
        } else {
            (id1 > 0 && comp1 == 0) || (id2 > 0 && comp2 == 0)
        };
        if !below.is_mark() || !together {
            return false;
        }
        let Some(index) = coverage_index(st.offset16(4), below.codepoint) else {
            return false;
        };
        self.attach_mark(st, mark_index, index, st.offset16(10), it.idx)
    }
}

/// MarkBasePosFormat1::accept().
fn accept_base(glyphs: &[GlyphInfo], i: usize) -> bool {
    let (Some(glyph), Some(before)) = (glyphs.get(i), glyphs.get(i.wrapping_sub(1))) else {
        return true;
    };
    !glyph.multiplied()
        || glyph.lig_comp() == 0
        || before.is_mark()
        || !before.multiplied()
        || glyph.lig_id() != before.lig_id()
        || glyph.lig_comp() != before.lig_comp() + 1
}

fn accept_ligature(glyphs: &[GlyphInfo], i: usize) -> bool {
    glyphs
        .get(i)
        .is_some_and(|glyph| !glyph.multiplied() || glyph.lig_comp() == 0)
}

/// The glyph that `i` hangs off, `chain` further on.
fn attached_to(i: usize, chain: i16, len: usize) -> Option<usize> {
    i.checked_add_signed(isize::from(chain))
        .filter(|&parent| parent < len)
}

/// resolve_cross_offset().
fn cross_offset(positions: &[GlyphPosition], glyph_pos: usize) -> i32 {
    let mut i = glyph_pos;
    let mut offset = 0i32;
    // As many steps as glyphs: a damaged font can make a loop.
    for step in 0..=positions.len() {
        let Some(pos) = positions.get(i) else {
            break;
        };
        offset = if step == 0 {
            pos.y_offset
        } else {
            offset.saturating_add(pos.y_offset)
        };
        if pos.attach_type & ATTACH_TYPE_CURSIVE == 0 || pos.attach_chain == 0 {
            break;
        }
        match attached_to(i, pos.attach_chain, positions.len()) {
            Some(parent) => i = parent,
            None => break,
        }
    }
    offset
}

/// Links of attached glyphs, from the first on: each glyph hangs off the next.
struct Links {
    nodes: [u16; MAX_ATTACH_DEPTH + 2],
    count: usize,
}

impl Links {
    fn from(node: usize) -> Self {
        let mut nodes = [0; MAX_ATTACH_DEPTH + 2];
        let [first, ..] = &mut nodes;
        *first = node as u16;
        Self { nodes, count: 0 }
    }

    fn push(&mut self, parent: usize) {
        if let Some(node) = self.nodes.get_mut(self.count + 1) {
            *node = parent as u16;
            self.count += 1;
        }
    }

    /// (glyph, the glyph it hangs off), the last link first.
    fn last_first(&self) -> impl Iterator<Item = (usize, usize)> + '_ {
        let nodes = self.nodes.get(..=self.count).unwrap_or_default();
        nodes
            .array_windows()
            .rev()
            .map(|&[i, j]| (usize::from(i), usize::from(j)))
    }
}

/// reverse_cursive_minor_offset(): the old cursive chain of `child` now hangs off it, so reverse
/// every link along that chain (stopping at `new_parent`), innermost first.
fn reverse_cursive_minor_offset(positions: &mut [GlyphPosition], child: usize, new_parent: usize) {
    let len = positions.len();
    let hangs =
        |pos: &GlyphPosition| pos.attach_chain != 0 && pos.attach_type & ATTACH_TYPE_CURSIVE != 0;
    if !positions.get(child).is_some_and(hangs) {
        return;
    }
    let mut links = Links::from(child);
    let mut node = child;
    for _ in 0..=MAX_ATTACH_DEPTH {
        let Some(pos) = positions.get_mut(node).filter(|pos| hangs(pos)) else {
            break;
        };
        let chain = core::mem::take(&mut pos.attach_chain);
        match attached_to(node, chain, len).filter(|&parent| parent != new_parent) {
            Some(parent) => {
                links.push(parent);
                node = parent;
            }
            None => break,
        }
    }
    for (i, j) in links.last_first() {
        let Some(&from) = positions.get(i) else {
            continue;
        };
        if let Some(to) = positions.get_mut(j) {
            to.y_offset = 0i32.saturating_sub(from.y_offset);
            to.attach_chain = (i as i32 - j as i32) as i16;
            to.attach_type = from.attach_type;
        }
    }
}

/// propagate_attachment_offsets(): each attached glyph takes on the offset of the glyph it hangs
/// off (resolved first, up to MAX_ATTACH_DEPTH links), and marks cancel the advances between
/// them and their base. Run once, when GPOS is done.
pub fn propagate_attachment_offsets(buffer: &mut Buffer) {
    if !buffer.has_gpos_attachment {
        return;
    }
    let positions = &mut *buffer.pos;
    for start in 0..positions.len() {
        propagate_from(positions, start);
    }
}

fn propagate_from(positions: &mut [GlyphPosition], start: usize) {
    let len = positions.len();
    if positions.get(start).is_none_or(|pos| pos.attach_chain == 0) {
        return;
    }
    let mut links = Links::from(start);
    let mut node = start;
    // The chain of the last glyph is dropped, not followed.
    for depth in 0..=MAX_ATTACH_DEPTH {
        let Some(pos) = positions.get_mut(node) else {
            break;
        };
        let chain = core::mem::take(&mut pos.attach_chain);
        let Some(parent) = attached_to(node, chain, len).filter(|_| depth < MAX_ATTACH_DEPTH)
        else {
            break;
        };
        links.push(parent);
        if positions
            .get(parent)
            .is_none_or(|pos| pos.attach_chain == 0)
        {
            break;
        }
        node = parent;
    }
    for (i, j) in links.last_first() {
        let (Some(&(mut pos)), Some(&parent)) = (positions.get(i), positions.get(j)) else {
            continue;
        };
        if pos.attach_type & ATTACH_TYPE_CURSIVE != 0 {
            pos.y_offset = pos.y_offset.saturating_add(parent.y_offset);
        } else {
            pos.x_offset = pos.x_offset.saturating_add(parent.x_offset);
            for between in positions.get(j..i).unwrap_or_default() {
                pos.x_offset = pos.x_offset.saturating_sub(between.x_advance);
                pos.y_offset = pos.y_offset.saturating_sub(between.y_advance);
            }
            for between in positions.get(i..j).unwrap_or_default() {
                pos.x_offset = pos.x_offset.saturating_add(between.x_advance);
                pos.y_offset = pos.y_offset.saturating_add(between.y_advance);
            }
        }
        if let Some(slot) = positions.get_mut(i) {
            *slot = pos;
        }
    }
}
