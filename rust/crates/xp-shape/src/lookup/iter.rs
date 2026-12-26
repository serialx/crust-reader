#![forbid(unsafe_code)]
//! Walking the buffer from a position past the glyphs that a lookup ignores (matcher_t and
//! skipping_iterator_t).

use super::ApplyContext;
use crate::{
    buffer::GlyphInfo,
    face::Face,
    lookup_type::{lookup_flag, Gpos, Gsub},
    table::{class_of, coverage_index, Table},
};

/// Whether the lookup flags let a lookup see this glyph (check_glyph_property()).
pub(super) fn allowed(face: &Face, info: &GlyphInfo, lookup_props: u32) -> bool {
    let glyph_props = u32::from(info.glyph_props);
    if glyph_props & lookup_props & lookup_flag::IGNORE_FLAGS != 0 {
        return false;
    }
    if !info.is_mark() {
        return true;
    }
    // match_properties_mark(): the mark filtering set, else the mark attachment type.
    if lookup_props & lookup_flag::USE_MARK_FILTERING_SET != 0 {
        return face.mark_set_covers(lookup_props >> 16, info.codepoint);
    }
    let wanted = lookup_props & lookup_flag::MARK_ATTACHMENT_TYPE;
    wanted == 0 || wanted == glyph_props & lookup_flag::MARK_ATTACHMENT_TYPE
}

/// What the values of a rule stand for.
#[derive(Clone, Copy)]
pub(super) enum Kind<'a> {
    Glyph,
    /// Classes of this ClassDef table.
    Class(Table<'a>),
    /// Offsets of Coverage tables in the rule's own table.
    Coverage,
}

/// The values, two bytes each, that the next glyphs must match.
#[derive(Clone, Copy)]
pub(super) struct Sequence<'a> {
    pub kind: Kind<'a>,
    pub table: Table<'a>,
    pub offset: u32,
}

impl Sequence<'_> {
    /// Whether the next value matches `glyph`.
    pub fn matches(&self, glyph: u32) -> bool {
        let value = self.table.u16(self.offset);
        match self.kind {
            Kind::Glyph => glyph == u32::from(value),
            Kind::Class(class_def) => class_of(class_def, glyph) == value,
            Kind::Coverage => coverage_index(self.table.at(u32::from(value)), glyph).is_some(),
        }
    }

    pub fn advance(&mut self) {
        self.offset = self.offset.wrapping_add(2);
    }
}

/// Which glyphs an iterator is for.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Role {
    /// The glyphs a lookup changes: only those its mask selects.
    Input,
    /// Backtrack and lookahead.
    Context,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Verdict {
    Match,
    Mismatch,
    Skip,
}

pub(super) struct SkippyIter<'a> {
    face: &'a Face<'a>,
    /// The glyph it is at.
    pub idx: usize,
    pub lookup_props: u32,
    mask: u32,
    /// Where matches must stay, 0 for anywhere.
    syllable: u8,
    ignore_zwnj: bool,
    ignore_zwj: bool,
    ignore_hidden: bool,
    /// What the glyphs must match. `None`: any glyph that is not ignored.
    sequence: Option<Sequence<'a>>,
}

impl<'a> SkippyIter<'a> {
    /// Starts at `idx`, which is not itself looked at.
    pub fn new(
        c: &ApplyContext<'a>,
        role: Role,
        idx: usize,
        sequence: Option<Sequence<'a>>,
    ) -> Self {
        let context = role == Role::Context;
        Self {
            face: c.face,
            idx,
            lookup_props: c.lookup_props,
            mask: if context { !0 } else { c.settings.mask },
            syllable: if c.table == Gsub && c.settings.per_syllable {
                c.buffer.cur().syllable
            } else {
                0
            },
            ignore_zwnj: c.table == Gpos || (context && c.settings.auto_zwnj),
            ignore_zwj: context || c.settings.auto_zwj,
            ignore_hidden: c.table == Gpos,
            sequence,
        }
    }

    pub fn test(&self, info: &GlyphInfo) -> Verdict {
        if !allowed(self.face, info, self.lookup_props) {
            return Verdict::Skip;
        }
        // Default ignorables are skipped unless the rule asks for them.
        let ignorable = info.is_default_ignorable()
            && (self.ignore_zwnj || !info.is_zwnj())
            && (self.ignore_zwj || !info.is_zwj())
            && (self.ignore_hidden || !info.is_hidden());
        let selected =
            info.mask & self.mask != 0 && (self.syllable == 0 || self.syllable == info.syllable);
        let matches = selected
            && match &self.sequence {
                Some(sequence) => sequence.matches(info.codepoint),
                None => !ignorable,
            };
        if matches {
            Verdict::Match
        } else if ignorable {
            Verdict::Skip
        } else {
            Verdict::Mismatch
        }
    }

    /// Goes to the next glyph that the lookup does not ignore. `None` when it does not match.
    pub fn next<'g>(&mut self, glyphs: &'g [GlyphInfo]) -> Option<&'g GlyphInfo> {
        loop {
            self.idx += 1;
            let info = glyphs.get(self.idx)?;
            if let Some(matched) = self.step(info) {
                return matched.then_some(info);
            }
        }
    }

    /// The same, towards the start.
    pub fn prev<'g>(&mut self, glyphs: &'g [GlyphInfo]) -> Option<&'g GlyphInfo> {
        loop {
            self.idx = self.idx.checked_sub(1)?;
            let info = glyphs.get(self.idx)?;
            if let Some(matched) = self.step(info) {
                return matched.then_some(info);
            }
        }
    }

    /// Whether `info` matches; `None` to go on past it.
    fn step(&mut self, info: &GlyphInfo) -> Option<bool> {
        match self.test(info) {
            Verdict::Match => {
                if let Some(sequence) = &mut self.sequence {
                    sequence.advance();
                }
                Some(true)
            }
            Verdict::Mismatch => Some(false),
            Verdict::Skip => None,
        }
    }
}
