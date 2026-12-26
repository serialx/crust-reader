#![forbid(unsafe_code)]
//! Character-level preparation before glyphs exist: dotted circles between vowels that look
//! like another vowel (hb-ot-shaper-vowel-constraints.cc), and normalization
//! (hb-ot-shape-normalize.cc). Passes that rebuild the string write into `Buffer::scratch` and
//! swap it in.

use super::{
    syllables::push_scratch,
    tables::{COMPOSITIONS, DECOMPOSITIONS},
    unicode::{char_data, set_unicode_props, DOTTED_CIRCLE},
};
use crate::{
    buffer::{gc, uprops, Buffer, GlyphInfo},
    face::Face,
    plan::{Plan, Script, ShaperKind},
    sort::stable_sort,
};
use core::mem::swap;

/// Longest run of marks sorted by combining class (HB_OT_SHAPE_MAX_COMBINING_MARKS).
const MAX_COMBINING_MARKS: usize = 32;

/// Pairs of a vowel and the sign after it that look like another vowel. They apply within the
/// run's script.
#[rustfmt::skip]
static VOWEL_CONSTRAINTS: [[u16; 2]; 71] = [
    // Devanagari
    [0x0905, 0x093A], [0x0905, 0x093B], [0x0905, 0x093E], [0x0905, 0x0945], [0x0905, 0x0946],
    [0x0905, 0x0949], [0x0905, 0x094A], [0x0905, 0x094B], [0x0905, 0x094C], [0x0905, 0x094F],
    [0x0905, 0x0956], [0x0905, 0x0957], [0x0906, 0x093A], [0x0906, 0x0945], [0x0906, 0x0946],
    [0x0906, 0x0947], [0x0906, 0x0948], [0x0909, 0x0941], [0x090F, 0x0945], [0x090F, 0x0946],
    [0x090F, 0x0947],
    // Bengali
    [0x0985, 0x09BE], [0x098B, 0x09C3], [0x098C, 0x09E2],
    // Gurmukhi
    [0x0A05, 0x0A3E], [0x0A05, 0x0A48], [0x0A05, 0x0A4C], [0x0A72, 0x0A3F], [0x0A72, 0x0A40],
    [0x0A72, 0x0A47], [0x0A73, 0x0A41], [0x0A73, 0x0A42], [0x0A73, 0x0A4B],
    // Gujarati
    [0x0A85, 0x0ABE], [0x0A85, 0x0AC5], [0x0A85, 0x0AC7], [0x0A85, 0x0AC8], [0x0A85, 0x0AC9],
    [0x0A85, 0x0ACB], [0x0A85, 0x0ACC], [0x0AC5, 0x0ABE],
    // Oriya
    [0x0B05, 0x0B3E], [0x0B0F, 0x0B57], [0x0B13, 0x0B57],
    // Tamil
    [0x0B85, 0x0BC2],
    // Telugu
    [0x0C12, 0x0C4C], [0x0C12, 0x0C55], [0x0C3F, 0x0C55], [0x0C46, 0x0C55], [0x0C4A, 0x0C55],
    // Kannada
    [0x0C89, 0x0CBE], [0x0C8B, 0x0CBE], [0x0C92, 0x0CCC],
    // Malayalam
    [0x0D07, 0x0D57], [0x0D09, 0x0D57], [0x0D0E, 0x0D46], [0x0D12, 0x0D3E], [0x0D12, 0x0D57],
    // Sinhala
    [0x0D85, 0x0DCF], [0x0D85, 0x0DD0], [0x0D85, 0x0DD1], [0x0D8B, 0x0DDF], [0x0D8F, 0x0DDF],
    [0x0D94, 0x0DDF], [0x0D8D, 0x0DD8], [0x0D91, 0x0DCA], [0x0D91, 0x0DD9], [0x0D91, 0x0DDA],
    [0x0D91, 0x0DDC], [0x0D91, 0x0DDD], [0x0D91, 0x0DDE],
];

fn is_constrained(vowel: u32, sign: u32) -> bool {
    VOWEL_CONSTRAINTS
        .iter()
        .any(|&[a, b]| u32::from(a) == vowel && u32::from(b) == sign)
}

pub fn preprocess_vowel_constraints(script: Script, buffer: &mut Buffer) {
    let count = buffer.len();
    if count < 2 {
        return;
    }
    buffer.scratch.clear();
    let block = 0x0900 + 0x80 * script as u32;
    let mut inserted = false;
    let mut i = 0;
    while i + 1 < count && buffer.successful {
        let current = buffer.info.at(i).codepoint;
        let next = buffer.info.at(i + 1).codepoint;
        let mut matched = false;
        if (block..block + 0x80).contains(&current) {
            matched = is_constrained(current, next);
            // Devanagari RA, VIRAMA before independent I.
            if script == Script::Devanagari
                && (current, next) == (0x0930, 0x094D)
                && i + 2 < count
                && buffer.info.at(i + 2).codepoint == 0x0907
            {
                push_scratch(buffer, buffer.info.at(i));
                i += 1;
                matched = true;
            }
        }
        push_scratch(buffer, buffer.info.at(i));
        i += 1;
        if matched {
            // The circle copies the sign it precedes (as HarfBuzz's output_glyph()).
            let sign = buffer.info.at(i);
            let circle = GlyphInfo {
                codepoint: DOTTED_CIRCLE,
                unicode_props: sign.unicode_props & !uprops::CONTINUATION,
                ..sign
            };
            push_scratch(buffer, circle);
            push_scratch(buffer, sign);
            i += 1;
            inserted = true;
        }
    }
    if !inserted || !buffer.successful {
        return;
    }
    while i < count {
        push_scratch(buffer, buffer.info.at(i));
        i += 1;
    }
    swap(&mut buffer.info, &mut buffer.scratch);
}

/// The place of `key` in a table that is sorted by it.
fn find<const N: usize>(
    table: &'static [[u16; 3]; N],
    order: impl Fn(&[u16; 3]) -> core::cmp::Ordering,
) -> Option<&'static [u16; 3]> {
    table
        .binary_search_by(order)
        .ok()
        .and_then(|i| table.get(i))
}

fn decomposition(ab: u32) -> Option<(u32, u32)> {
    let &[_, a, b] = find(&DECOMPOSITIONS, |row| u32::from(row[0]).cmp(&ab))?;
    Some((a.into(), b.into()))
}

/// The most steps in which a character decomposes.
const MAX_DECOMPOSITION: usize = 2;

/// What the code below takes for granted about the tables.
const _: () = {
    let mut deepest = 0;
    let mut i = 0;
    while i < DECOMPOSITIONS.len() {
        assert!(i == 0 || DECOMPOSITIONS[i - 1][0] < DECOMPOSITIONS[i][0]);
        assert!(DECOMPOSITIONS[i][2] != 0);
        let mut steps = 1;
        let mut a = DECOMPOSITIONS[i][1];
        let mut j = 0;
        while j < DECOMPOSITIONS.len() {
            if DECOMPOSITIONS[j][0] == a {
                a = DECOMPOSITIONS[j][1];
                steps += 1;
                j = 0;
            } else {
                j += 1;
            }
        }
        if steps > deepest {
            deepest = steps;
        }
        i += 1;
    }
    assert!(deepest == MAX_DECOMPOSITION);
    let mut i = 1;
    while i < COMPOSITIONS.len() {
        let ([a, b, _], [c, d, _]) = (COMPOSITIONS[i - 1], COMPOSITIONS[i]);
        assert!(a < c || (a == c && b < d));
        i += 1;
    }
};

/// The normalizer, with the Indic and USE shapers' decompose and compose overrides
/// (decompose_indic, compose_indic, compose_use).
struct Normalizer<'a> {
    face: &'a Face<'a>,
    shaper: ShaperKind,
    buffer: &'a mut Buffer,
}

impl Normalizer<'_> {
    fn decompose_once(&self, ab: u32) -> Option<(u32, u32)> {
        // These are separate letters in the fonts of their scripts.
        if self.shaper == ShaperKind::Indic && matches!(ab, 0x0931 | 0x09DC | 0x09DD | 0x0B94) {
            return None;
        }
        decomposition(ab)
    }

    fn compose(&self, a: u32, b: u32) -> Option<u32> {
        // Split matras stay split: nothing composes onto a mark.
        if self.shaper != ShaperKind::Default && gc::is_mark(char_data(a).gen_cat) {
            return None;
        }
        // Bengali YYA is a composition exclusion the Indic shaper composes anyway.
        if self.shaper == ShaperKind::Indic && (a, b) == (0x09AF, 0x09BC) {
            return Some(0x09DF);
        }
        let &[_, _, ab] = find(&COMPOSITIONS, |row| {
            (u32::from(row[0]), u32::from(row[1])).cmp(&(a, b))
        })?;
        Some(ab.into())
    }

    fn output_char(&mut self, from: &GlyphInfo, codepoint: u32, glyph: u32) {
        let mut out = GlyphInfo {
            codepoint,
            glyph_index: glyph as u16,
            ..*from
        };
        set_unicode_props(&mut out, &mut self.buffer.has_default_ignorables);
        push_scratch(self.buffer, out);
    }

    /// Outputs what the character decomposes into; false when it does not decompose into
    /// characters the font maps. `shortest`: stop at the first step the font maps.
    fn decompose(&mut self, from: &GlyphInfo, shortest: bool) -> bool {
        // The second parts of the steps so far, and the last step whose first part is mapped.
        let mut seconds = [(0, 0); MAX_DECOMPOSITION];
        let mut mapped = None;
        let mut ab = from.codepoint;
        for (step, second) in seconds.iter_mut().enumerate() {
            let Some((a, b)) = self.decompose_once(ab) else {
                break;
            };
            let Some(glyph) = self.face.nominal_glyph(b) else {
                break;
            };
            *second = (b, glyph);
            if let Some(glyph) = self.face.nominal_glyph(a) {
                mapped = Some((step, a, glyph));
                if shortest {
                    break;
                }
            }
            ab = a;
        }
        let Some((step, a, glyph)) = mapped else {
            return false;
        };
        self.output_char(from, a, glyph);
        for &(b, glyph) in seconds.iter().take(step + 1).rev() {
            self.output_char(from, b, glyph);
        }
        true
    }

    fn next_char(&mut self, glyph: u32) {
        let out = GlyphInfo {
            glyph_index: glyph as u16,
            ..self.buffer.cur()
        };
        self.buffer.idx += 1;
        push_scratch(self.buffer, out);
    }

    fn decompose_current(&mut self, shortest: bool) {
        let current = self.buffer.cur();
        let glyph = self.face.nominal_glyph(current.codepoint);
        match glyph {
            Some(glyph) if shortest => self.next_char(glyph),
            _ if self.decompose(&current, shortest) => self.buffer.idx += 1,
            _ => self.next_char(glyph.unwrap_or(0)),
        }
    }

    /// The end of the run of characters from `start` on that are marks, or that are not.
    fn run_end(&self, start: usize, marks: bool) -> usize {
        let rest = self.buffer.info.get(start..).unwrap_or_default();
        let run = rest.iter().take_while(|g| g.is_unicode_mark() == marks);
        start + run.count()
    }

    /// First round: decompose. Returns true when the text has no marks, so nothing needs
    /// reordering or recomposing.
    fn decompose_all(&mut self, might_short_circuit: bool) -> bool {
        let count = self.buffer.len();
        self.buffer.scratch.clear();
        self.buffer.idx = 0;
        let mut all_simple = true;
        while self.buffer.idx < count && self.buffer.successful {
            let mut end = self.run_end(self.buffer.idx + 1, false);
            if end < count {
                end -= 1; // leave one base for the marks to cluster with
            }
            while self.buffer.idx < end {
                self.decompose_current(might_short_circuit);
            }
            if self.buffer.idx == count {
                break;
            }
            all_simple = false;
            // A base and its marks always decompose fully.
            let end = self.run_end(self.buffer.idx + 1, true);
            while self.buffer.idx < end {
                self.decompose_current(false);
            }
        }
        swap(&mut self.buffer.info, &mut self.buffer.scratch);
        all_simple
    }

    /// Second round: marks in combining-class order.
    fn reorder_marks(&mut self) {
        for marks in self
            .buffer
            .info
            .split_mut(|glyph| glyph.combining_class() == 0)
        {
            if marks.len() <= MAX_COMBINING_MARKS {
                stable_sort(marks, |a, b| a.combining_class() < b.combining_class());
            }
        }
    }

    /// Third round: recompose marks onto their starter when nothing between them blocks it and
    /// the font maps the composition.
    fn recompose(&mut self) {
        self.buffer.scratch.clear();
        let mut starter = 0;
        for i in 0..self.buffer.len() {
            let current = self.buffer.info.at(i);
            let out = &self.buffer.scratch;
            if let Some(last) = out
                .len()
                .checked_sub(1)
                .filter(|_| current.is_unicode_mark())
            {
                let base = out.at(starter);
                let blocked =
                    starter != last && out.at(last).combining_class() >= current.combining_class();
                let composed = if blocked {
                    None
                } else {
                    self.compose(base.codepoint, current.codepoint)
                };
                let glyph = composed.and_then(|cp| Some((cp, self.face.nominal_glyph(cp)?)));
                if let Some((codepoint, glyph)) = glyph {
                    let mut composed = GlyphInfo {
                        codepoint,
                        glyph_index: glyph as u16,
                        ..base
                    };
                    set_unicode_props(&mut composed, &mut self.buffer.has_default_ignorables);
                    self.buffer.scratch.set(starter, composed);
                    continue;
                }
            }
            self.buffer.scratch.push(current); // recomposing only shrinks the string
            if current.combining_class() == 0 {
                starter = self.buffer.scratch.len() - 1;
            }
        }
        swap(&mut self.buffer.info, &mut self.buffer.scratch);
    }
}

pub fn normalize(face: &Face, plan: &Plan, buffer: &mut Buffer) {
    if buffer.is_empty() {
        return;
    }
    let mut normalizer = Normalizer {
        face,
        shaper: plan.shaper,
        buffer,
    };
    // The Indic shapers decompose everything (COMPOSED_DIACRITICS_NO_SHORT_CIRCUIT); the
    // default shaper keeps characters the font maps.
    let all_simple = normalizer.decompose_all(plan.shaper == ShaperKind::Default);
    if normalizer.buffer.successful && !all_simple {
        normalizer.reorder_marks();
        normalizer.recompose();
    }
}
