#![forbid(unsafe_code)]
//! Finding syllables, and what the Indic and USE shapers do with them alike.

use super::{tables, unicode::DOTTED_CIRCLE};
use crate::{
    buffer::{Buffer, GlyphInfo, CONTEXT_MASK},
    face::Face,
};
use core::mem::swap;

/// A generated syllable scanner (`tables`).
pub struct Scanner {
    classes: &'static [u8; tables::CATEGORY_COUNT],
    class_count: usize,
    transitions: &'static [u8],
    accept: &'static [u8],
}

pub static INDIC: Scanner = Scanner {
    classes: &tables::INDIC_CLASSES,
    class_count: tables::INDIC_CLASS_COUNT,
    transitions: &tables::INDIC_TRANSITIONS,
    accept: &tables::INDIC_ACCEPT,
};

pub static USE: Scanner = Scanner {
    classes: &tables::USE_CLASSES,
    class_count: tables::USE_CLASS_COUNT,
    transitions: &tables::USE_TRANSITIONS,
    accept: &tables::USE_ACCEPT,
};

impl Scanner {
    /// Length and type of the longest syllable at the start of a category sequence, with the
    /// semantics of the Ragel scanners that HarfBuzz uses: longest match first, the earlier
    /// pattern on a tie. `None` for an empty sequence; every scanner accepts any character.
    pub fn longest(&self, categories: impl Iterator<Item = u8>) -> Option<(usize, u8)> {
        let mut state = 0;
        let mut best = None;
        for (i, category) in categories.enumerate() {
            let class = self.classes.get(usize::from(category)).map_or(0, |&c| c);
            let next = self
                .transitions
                .get(state * self.class_count + usize::from(class));
            state = match next {
                Some(&next) if next != tables::NO_TRANSITION => usize::from(next),
                _ => break,
            };
            match self.accept.get(state) {
                Some(&kind) if kind != tables::NO_ACCEPT => best = Some((i + 1, kind)),
                _ => {}
            }
        }
        best
    }
}

/// Numbers syllables 1 to 15 and around, so that neighbours always differ.
pub struct Serial(u32);

impl Serial {
    pub const FIRST: Self = Self(1);
    /// The syllable byte of the next syllable, which has type `kind`.
    pub fn next(&mut self, kind: u8) -> u8 {
        let syllable = GlyphInfo::pack_syllable(self.0, kind);
        self.0 = if self.0 == 15 { 1 } else { self.0 + 1 };
        syllable
    }
}

/// The end of the syllable (a run of equal syllable bytes) that starts at `start`; `None` at
/// the end of the string.
pub fn syllable_end(info: &[GlyphInfo], start: usize) -> Option<usize> {
    let (first, rest) = info.get(start..)?.split_first()?;
    let more = rest.iter().take_while(|g| g.syllable == first.syllable);
    Some(start + 1 + more.count())
}

/// Calls `f(buffer, start, end)` for each syllable. `f` keeps the length and the syllable
/// bytes of the string.
pub fn for_each_syllable(buffer: &mut Buffer, mut f: impl FnMut(&mut Buffer, usize, usize)) {
    let mut start = 0;
    while let Some(end) = syllable_end(&buffer.info, start) {
        f(buffer, start, end);
        start = end;
    }
}

/// The glyphs `start..end`, none if they are not all there.
pub fn glyphs(buffer: &mut Buffer, start: usize, end: usize) -> &mut [GlyphInfo] {
    buffer.info.get_mut(start..end).unwrap_or_default()
}

/// Appends to the scratch string. Fails the run at its longest allowed length.
pub fn push_scratch(buffer: &mut Buffer, glyph: GlyphInfo) {
    if buffer.scratch.len() >= buffer.max_length || !buffer.scratch.push(glyph) {
        buffer.successful = false;
    }
}

/// The dotted circle a broken syllable gets.
pub struct Circle {
    /// Syllable type of the broken syllables.
    pub broken: u8,
    pub category: u8,
    pub position: u8,
    /// Category of the repha that stays before the circle.
    pub repha: u8,
}

/// Puts a dotted circle in each broken syllable (hb_syllabic_insert_dotted_circles()).
pub fn insert_dotted_circles(face: &Face, buffer: &mut Buffer, circle: &Circle) {
    if !buffer.has_broken_syllable {
        return;
    }
    let Some(codepoint) = face.nominal_glyph(DOTTED_CIRCLE) else {
        return;
    };
    buffer.scratch.clear();
    let mut i = 0;
    let mut last_syllable = 0;
    while i < buffer.len() && buffer.successful {
        let glyph = buffer.info.at(i);
        if last_syllable == glyph.syllable
            || glyph.syllable_type() != circle.broken
            || (buffer.partial_context && glyph.mask & CONTEXT_MASK != 0)
        {
            push_scratch(buffer, glyph);
            i += 1;
            continue;
        }
        last_syllable = glyph.syllable;
        while let Some(&repha) = buffer.info.get(i) {
            if repha.syllable != last_syllable || repha.category != circle.repha {
                break;
            }
            push_scratch(buffer, repha);
            i += 1;
        }
        push_scratch(
            buffer,
            GlyphInfo {
                codepoint,
                mask: glyph.mask,
                syllable: glyph.syllable,
                category: circle.category,
                position: circle.position,
                ..Default::default()
            },
        );
    }
    if buffer.successful {
        swap(&mut buffer.info, &mut buffer.scratch);
    }
}
