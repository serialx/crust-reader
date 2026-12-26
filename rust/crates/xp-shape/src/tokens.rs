#![forbid(unsafe_code)]
//! Shaped text as UTF-8 of private-use characters. `xp_core::textm::shaping` reads it.
//!
//! * Glyph: U+F0000 + glyph ID.
//! * Advance: U+FE000 + advance in 12.4 pixels, for the glyph that follows.
//! * Offset: U+100000 + (dx, dy) in whole pixels, one signed byte each, for that glyph.

const GLYPH: u32 = 0xF0000;
pub const MAX_GLYPH: u32 = 0xDFFF;
const ADVANCE: u32 = 0xFE000;
const MAX_ADVANCE: i32 = 0x1FFD;
const OFFSET: u32 = 0x100000;

pub fn glyph(id: u32) -> u32 {
    GLYPH + if id <= MAX_GLYPH { id } else { 0 }
}
pub fn advance(advance: i32) -> u32 {
    ADVANCE + advance.clamp(0, MAX_ADVANCE) as u32
}
pub fn offset(dx: i32, dy: i32) -> u32 {
    let byte = |v: i32| u32::from(v.clamp(-128, 127) as u8);
    OFFSET | byte(dx) << 8 | byte(dy)
}

/// UTF-8 of a token. All of them take four bytes.
pub fn utf8(cp: u32) -> [u8; 4] {
    let tail = |shift: u32| 0x80 | (cp >> shift & 0x3F) as u8;
    [0xF0 | (cp >> 18) as u8, tail(12), tail(6), tail(0)]
}

/// Whether `text` starts with a character that would read as a token.
pub fn starts_token(text: &[u8]) -> bool {
    matches!(
        text,
        [0xF3, 0xB0..=0xBF, 0x80..=0xBF, 0x80..=0xBF, ..]
            | [0xF4, 0x80..=0x8F, 0x80..=0xBF, 0x80..=0xBF, ..]
    )
}
