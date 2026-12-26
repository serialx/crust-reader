#![forbid(unsafe_code)]
//! The Indic scripts in text: where a run starts and ends, and where a run may be split.

use crate::{
    buffer::gc,
    plan::Script,
    shaper::unicode::{char_data, DOTTED_CIRCLE, ZWJ, ZWNJ},
};

const FIRST: u32 = 0x0900;
const LAST: u32 = 0x0DFF;
/// Written before the consonant whose syllable it belongs to.
const MALAYALAM_DOT_REPH: u32 = 0x0D4E;

pub const SCRIPTS: [Script; 10] = [
    Script::Devanagari,
    Script::Bengali,
    Script::Gurmukhi,
    Script::Gujarati,
    Script::Oriya,
    Script::Tamil,
    Script::Telugu,
    Script::Kannada,
    Script::Malayalam,
    Script::Sinhala,
];

/// Letter KA: a font that maps it draws the script.
pub fn probe(script: Script) -> u32 {
    let ka = if script == Script::Sinhala {
        0x1A
    } else {
        0x15
    };
    FIRST + 0x80 * script as u32 + ka
}

/// Characters that every Indic script uses and that belong to the text around them: the Vedic
/// stress signs, the dandas, the joiners and the dotted circle.
fn is_shared(cp: u32) -> bool {
    matches!(
        cp,
        0x0951..=0x0954 | 0x0964 | 0x0965 | ZWNJ | ZWJ | DOTTED_CIRCLE
    )
}

/// The script `cp` is written in. `None` for shared and other characters.
pub fn script_of(cp: u32) -> Option<Script> {
    if is_shared(cp) {
        return None;
    }
    SCRIPTS.get((cp.checked_sub(FIRST)? >> 7) as usize).copied()
}

/// Whether the text holds a byte pair that starts a character of the Indic blocks.
pub fn contains_indic(text: &[u8]) -> bool {
    text.windows(2)
        .any(|pair| matches!(pair, [0xE0, 0xA4..=0xB7]))
}

/// The character at the start of `text` if it can be part of a run. Those all take three bytes.
pub fn run_character(text: &[u8]) -> Option<u32> {
    match *text {
        [0xE0, b @ 0xA4..=0xB7, c @ 0x80..=0xBF, ..] => {
            Some(u32::from(b & 0x3F) << 6 | u32::from(c & 0x3F))
        }
        [0xE2, 0x80, 0x8C, ..] => Some(ZWNJ),
        [0xE2, 0x80, 0x8D, ..] => Some(ZWJ),
        [0xE2, 0x97, 0x8C, ..] => Some(DOTTED_CIRCLE),
        _ => None,
    }
}

/// The run that `text` starts with: one script's text and the shared characters around it.
/// Returns its length in bytes, 0 for none, and its script, `None` for shared characters alone.
pub fn scan_run(text: &[u8]) -> (usize, Option<Script>) {
    let mut script = None;
    let mut length = 0;
    while let Some(cp) = text.get(length..).and_then(run_character) {
        if let Some(found) = script_of(cp) {
            if script.is_some_and(|script| script != found) {
                break;
            }
            script = Some(found);
        }
        length += 3;
    }
    (length, script)
}

/// False when a break between `previous` and `current` would split an Indic syllable: before a
/// dependent sign, after a virama or dot reph, or at a joiner inside Indic text.
pub fn syllable_break_allowed(previous: u32, current: u32) -> bool {
    let is_sign = (FIRST..=LAST).contains(&current)
        && gc::is_mark(char_data(current).gen_cat)
        // The C++ list of signs is that of Unicode 15, without these two Oriya signs.
        && !matches!(current, 0x0B53 | 0x0B54);
    let after_virama = char_data(previous).ccc == 9 || previous == MALAYALAM_DOT_REPH;
    let steers = matches!(current, ZWNJ | ZWJ) && script_of(previous).is_some();
    let binds = previous == ZWJ && script_of(current).is_some();
    !(is_sign || after_virama || steers || binds)
}
