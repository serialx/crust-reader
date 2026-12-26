#![forbid(unsafe_code)]
//! Indic syllable reordering for text drawn without OpenType shaping (`IndicReorder`).
//!
//! Glyphs are drawn left to right, so logical-order text puts pre-base vowel signs after their
//! consonant. This rewrites each syllable into visual order:
//!   * pre-base vowel signs move in front of the consonant cluster,
//!   * two-part vowels split around it (U+09CB -> U+09C7 + cluster + U+09BE),
//!   * nukta sequences use the precomposed letters.
//!
//! A syllable-initial reph (ra + virama before a consonant) stays in front of the cluster.
//! Conjuncts are not formed; they still show a virama.

use super::unicode::{char_data, ZWJ, ZWNJ};
use crate::{buffer::gc, list::List};

/// A vowel sign drawn wholly or partly before its consonant cluster: `[sign, pre, post, post]`.
/// `pre` is drawn in front, the `post` signs (0 = none) after it.
type PreBaseVowel = [u16; 4];
/// A consonant with a nukta sign has a precomposed letter: `[consonant, letter]`.
type NuktaLetter = [u16; 2];

struct ScriptRules {
    /// First and last letters of ranges.
    consonants: &'static [[u16; 2]],
    /// Forms the reph when it starts a cluster.
    ra: u16,
    /// Whether a bare virama binds the next consonant into the cluster. Tamil and Sinhala show
    /// the virama and start a new syllable unless a ZWJ asks for a conjunct.
    virama_joins: bool,
    pre_base_vowels: &'static [PreBaseVowel],
    nukta_letters: &'static [NuktaLetter],
}

/// In Unicode block order, like `plan::Script`. Telugu and Kannada draw every vowel sign above,
/// below or after the base.
#[rustfmt::skip]
static RULES: [ScriptRules; 10] = [
    // Devanagari
    ScriptRules {
        consonants: &[[0x0915, 0x0939], [0x0958, 0x095F], [0x0978, 0x097F]],
        ra: 0x0930,
        virama_joins: true,
        pre_base_vowels: &[[0x093F, 0x093F, 0, 0], [0x094E, 0x094E, 0, 0]],
        nukta_letters: &[
            [0x0915, 0x0958], [0x0916, 0x0959], [0x0917, 0x095A], [0x091C, 0x095B],
            [0x0921, 0x095C], [0x0922, 0x095D], [0x0928, 0x0929], [0x092B, 0x095E],
            [0x092F, 0x095F], [0x0930, 0x0931], [0x0933, 0x0934],
        ],
    },
    // Bengali
    ScriptRules {
        consonants: &[[0x0995, 0x09B9], [0x09DC, 0x09DF], [0x09F0, 0x09F1]],
        ra: 0x09B0,
        virama_joins: true,
        pre_base_vowels: &[
            [0x09BF, 0x09BF, 0, 0], [0x09C7, 0x09C7, 0, 0], [0x09C8, 0x09C8, 0, 0],
            [0x09CB, 0x09C7, 0x09BE, 0], [0x09CC, 0x09C7, 0x09D7, 0],
        ],
        nukta_letters: &[[0x09A1, 0x09DC], [0x09A2, 0x09DD], [0x09AF, 0x09DF]],
    },
    // Gurmukhi
    ScriptRules {
        consonants: &[[0x0A15, 0x0A39], [0x0A59, 0x0A5E]],
        ra: 0x0A30,
        virama_joins: true,
        pre_base_vowels: &[[0x0A3F, 0x0A3F, 0, 0]],
        nukta_letters: &[
            [0x0A16, 0x0A59], [0x0A17, 0x0A5A], [0x0A1C, 0x0A5B], [0x0A2B, 0x0A5E],
            [0x0A32, 0x0A33], [0x0A38, 0x0A36],
        ],
    },
    // Gujarati
    ScriptRules {
        consonants: &[[0x0A95, 0x0AB9], [0x0AF9, 0x0AF9]],
        ra: 0x0AB0,
        virama_joins: true,
        pre_base_vowels: &[[0x0ABF, 0x0ABF, 0, 0]],
        nukta_letters: &[],
    },
    // Oriya
    ScriptRules {
        consonants: &[[0x0B15, 0x0B39], [0x0B5C, 0x0B5F], [0x0B71, 0x0B71]],
        ra: 0x0B30,
        virama_joins: true,
        pre_base_vowels: &[
            [0x0B47, 0x0B47, 0, 0], [0x0B48, 0x0B47, 0x0B56, 0], [0x0B4B, 0x0B47, 0x0B3E, 0],
            [0x0B4C, 0x0B47, 0x0B57, 0],
        ],
        nukta_letters: &[[0x0B21, 0x0B5C], [0x0B22, 0x0B5D]],
    },
    // Tamil
    ScriptRules {
        consonants: &[[0x0B95, 0x0BB9]],
        ra: 0x0BB0,
        virama_joins: false,
        pre_base_vowels: &[
            [0x0BC6, 0x0BC6, 0, 0], [0x0BC7, 0x0BC7, 0, 0], [0x0BC8, 0x0BC8, 0, 0],
            [0x0BCA, 0x0BC6, 0x0BBE, 0], [0x0BCB, 0x0BC7, 0x0BBE, 0], [0x0BCC, 0x0BC6, 0x0BD7, 0],
        ],
        nukta_letters: &[],
    },
    // Telugu
    ScriptRules {
        consonants: &[[0x0C15, 0x0C39], [0x0C58, 0x0C5A]],
        ra: 0x0C30,
        virama_joins: true,
        pre_base_vowels: &[],
        nukta_letters: &[],
    },
    // Kannada
    ScriptRules {
        consonants: &[[0x0C95, 0x0CB9], [0x0CDD, 0x0CDE]],
        ra: 0x0CB0,
        virama_joins: true,
        pre_base_vowels: &[],
        nukta_letters: &[],
    },
    // Malayalam
    ScriptRules {
        consonants: &[[0x0D15, 0x0D3A]],
        ra: 0x0D30,
        virama_joins: true,
        pre_base_vowels: &[
            [0x0D46, 0x0D46, 0, 0], [0x0D47, 0x0D47, 0, 0], [0x0D48, 0x0D48, 0, 0],
            [0x0D4A, 0x0D46, 0x0D3E, 0], [0x0D4B, 0x0D47, 0x0D3E, 0], [0x0D4C, 0x0D46, 0x0D57, 0],
        ],
        nukta_letters: &[],
    },
    // Sinhala
    ScriptRules {
        consonants: &[[0x0D9A, 0x0DC6]],
        ra: 0x0DBB,
        virama_joins: false,
        pre_base_vowels: &[
            [0x0DD9, 0x0DD9, 0, 0], [0x0DDA, 0x0DD9, 0x0DCA, 0], [0x0DDB, 0x0DDB, 0, 0],
            [0x0DDC, 0x0DD9, 0x0DCF, 0], [0x0DDD, 0x0DD9, 0x0DCF, 0x0DCA], [0x0DDE, 0x0DD9, 0x0DDF, 0],
        ],
        nukta_letters: &[],
    },
];

/// UTF-8 text that is read from the front.
#[derive(Clone, Copy)]
struct Text<'a>(&'a [u8]);

impl<'a> Text<'a> {
    /// Takes one step: a character of the Indic blocks or a joiner, all of three bytes, or one
    /// byte of anything else, for which the character is 0. Damaged UTF-8 falls in the second
    /// group, and no sequence of the first can start inside another character.
    fn next(self) -> (u32, Text<'a>) {
        let (cp, length) = match *self.0 {
            [0xE0, b @ 0xA4..=0xB7, c @ 0x80..=0xBF, ..] => {
                (u32::from(b & 0x3F) << 6 | u32::from(c & 0x3F), 3)
            }
            [0xE2, 0x80, 0x8C, ..] => (ZWNJ, 3),
            [0xE2, 0x80, 0x8D, ..] => (ZWJ, 3),
            _ => (0, 1),
        };
        (cp, Text(self.0.get(length..).unwrap_or_default()))
    }

    fn peek(self) -> u32 {
        self.next().0
    }

    /// What was read between `self` and `end`, a later state of the same text.
    fn until(self, end: Text) -> Text<'a> {
        let length = self.0.len().saturating_sub(end.0.len());
        Text(self.0.get(..length).unwrap_or_default())
    }
}

fn is_nukta(cp: u32) -> bool {
    char_data(cp).ccc == 7
}
fn is_virama(cp: u32) -> bool {
    char_data(cp).ccc == 9
}

/// Vowel signs and modifiers (candrabindu, anusvara, visarga, length marks): everything that
/// follows a consonant cluster within one syllable.
fn is_syllable_tail(cp: u32) -> bool {
    // The C++ list of signs is that of Unicode 15, without these two Oriya signs.
    let is_newer = matches!(cp, 0x0B53 | 0x0B54);
    let data = char_data(cp);
    gc::is_mark(data.gen_cat) && !matches!(data.ccc, 7 | 9) && !is_newer
}

/// The rules of the script that `cp` is written in.
fn rules_for(cp: u32) -> Option<&'static ScriptRules> {
    RULES.get((cp.checked_sub(0x0900)? >> 7) as usize)
}

impl ScriptRules {
    fn is_consonant(&self, cp: u32) -> bool {
        self.consonants
            .iter()
            .any(|&[first, last]| (u32::from(first)..=u32::from(last)).contains(&cp))
    }

    fn pre_base_vowel(&self, cp: u32) -> Option<&PreBaseVowel> {
        let is_sign = |&&[sign, ..]: &&PreBaseVowel| u32::from(sign) == cp;
        self.pre_base_vowels.iter().find(is_sign)
    }

    fn with_nukta(&self, cp: u32) -> Option<u16> {
        let mut letters = self.nukta_letters.iter();
        letters
            .find(|&&[base, _]| u32::from(base) == cp)
            .map(|&[_, letter]| letter)
    }

    /// Whether the text starts with ra + virama before a consonant: the text after the virama.
    fn after_reph<'a>(&self, text: Text<'a>) -> Option<Text<'a>> {
        let (ra, after_ra) = text.next();
        let (virama, rest) = after_ra.next();
        let is_reph =
            ra == u32::from(self.ra) && is_virama(virama) && self.is_consonant(rest.peek());
        is_reph.then_some(rest)
    }

    /// The text after the consonant cluster it starts with: C[N] (H [ZWJ] C[N])* [H [ZWJ|ZWNJ]],
    /// where a bare H only continues the cluster in scripts whose virama joins.
    fn after_cluster<'a>(&self, text: Text<'a>) -> Text<'a> {
        let mut rest = after_consonant(text);
        loop {
            let (virama, after_virama) = rest.next();
            if !is_virama(virama) {
                return rest;
            }
            let (joiner, after_joiner) = after_virama.next();
            let next = if joiner == ZWJ {
                after_joiner
            } else {
                after_virama
            };
            if (joiner == ZWJ || self.virama_joins) && self.is_consonant(next.peek()) {
                rest = after_consonant(next);
            } else if matches!(joiner, ZWJ | ZWNJ) {
                return after_joiner;
            } else {
                return after_virama;
            }
        }
    }
}

/// The text after one consonant and an optional nukta.
fn after_consonant(text: Text) -> Text {
    let (_, rest) = text.next();
    match rest.next() {
        (nukta, after) if is_nukta(nukta) => after,
        _ => rest,
    }
}

/// The reordered text while it grows.
struct Output<'a> {
    text: &'a mut List<u8>,
    changed: bool,
}

impl Output<'_> {
    /// `None` when there is no memory.
    fn bytes(&mut self, bytes: &[u8]) -> Option<()> {
        if self.text.extend(bytes) {
            return Some(());
        }
        // Split vowels made the text longer than it was: make room for several more.
        let needed = self.text.len().saturating_add(bytes.len());
        let room = needed.saturating_add(needed / 4);
        (self.text.reserve(room) && self.text.extend(bytes)).then_some(())
    }

    /// Appends a character of the Indic blocks.
    fn character(&mut self, cp: u16) -> Option<()> {
        self.bytes(&[0xE0, 0x80 | (cp >> 6) as u8 & 0x3F, 0x80 | cp as u8 & 0x3F])
    }

    /// One syllable; returns the text after it.
    fn syllable<'a>(&mut self, rules: &ScriptRules, text: Text<'a>) -> Option<Text<'a>> {
        // Without a reph glyph, ra + virama stays a spacing prefix; the vowel sign belongs in
        // front of the consonant it is pronounced with.
        let cluster = rules.after_reph(text).unwrap_or(text);
        self.bytes(text.until(cluster).0)?;
        let signs = rules.after_cluster(cluster);
        let mut rest = signs;
        loop {
            let (sign, after) = rest.next();
            if !is_syllable_tail(sign) {
                break;
            }
            if let Some(&[_, pre, ..]) = rules.pre_base_vowel(sign) {
                self.character(pre)?;
                self.changed = true;
            }
            rest = after;
        }
        self.cluster(rules, cluster.until(signs))?;
        let mut signs = signs.until(rest);
        while !signs.0.is_empty() {
            let (sign, after) = signs.next();
            match rules.pre_base_vowel(sign) {
                Some(&[_, _, first, second]) => {
                    for post in [first, second] {
                        if post != 0 {
                            self.character(post)?;
                        }
                    }
                }
                None => self.bytes(signs.until(after).0)?,
            }
            signs = after;
        }
        Some(rest)
    }

    /// The consonant cluster, with nukta letters composed.
    fn cluster(&mut self, rules: &ScriptRules, mut text: Text) -> Option<()> {
        while !text.0.is_empty() {
            let (cp, mut after) = text.next();
            let (next, after_next) = after.next();
            match rules.with_nukta(cp) {
                Some(letter) if is_nukta(next) => {
                    self.character(letter)?;
                    self.changed = true;
                    after = after_next;
                }
                _ => self.bytes(text.until(after).0)?,
            }
            text = after;
        }
        Some(())
    }

    fn all(&mut self, mut text: Text) -> Option<()> {
        while !text.0.is_empty() {
            let (cp, after) = text.next();
            text = match rules_for(cp).filter(|rules| rules.is_consonant(cp)) {
                Some(rules) => self.syllable(rules, text)?,
                None => {
                    self.bytes(text.until(after).0)?;
                    after
                }
            };
        }
        Some(())
    }
}

/// Writes the text in visual order to `out` and returns true when that changes anything. False,
/// with `out` unspecified, when the text (UTF-8 up to the first NUL) needs no reordering or
/// memory is short: it is then drawn as it is.
#[must_use]
pub fn reorder_for_display(text: &[u8], out: &mut List<u8>) -> bool {
    let text = text.split(|&byte| byte == 0).next().unwrap_or_default();
    let starts_indic = |bytes: &[u8]| matches!(bytes, [0xE0, 0xA4..=0xB7]);
    if !text.windows(2).any(starts_indic) {
        return false;
    }
    out.clear();
    if !out.reserve(text.len().saturating_add(8)) {
        return false;
    }
    let mut output = Output {
        text: out,
        changed: false,
    };
    output.all(Text(text)).is_some() && output.changed
}
