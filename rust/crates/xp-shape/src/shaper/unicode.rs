#![forbid(unsafe_code)]
//! What the shaper knows about characters: properties, categories, language systems
//! (`charData`, `setUnicodeProps`, `languageTagsFor`).

use super::tables;
use crate::buffer::{gc, uprops, GlyphInfo};

pub const ZWNJ: u32 = 0x200C;
pub const ZWJ: u32 = 0x200D;
pub const DOTTED_CIRCLE: u32 = 0x25CC;

/// Data of one character.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(C)]
pub struct CharData {
    pub gen_cat: u8,
    /// Modified combining class.
    pub ccc: u8,
    pub indic_category: u8,
    pub indic_position: u8,
    pub use_category: u8,
    pub ignorable: bool,
}

pub fn char_data(cp: u32) -> CharData {
    let packed = match cp {
        tables::FIRST..=tables::LAST => tables::PROPS_INDEX
            .get((cp - tables::FIRST) as usize)
            .and_then(|&index| tables::PROPS.get(usize::from(index)))
            .copied()
            .unwrap_or(0),
        ZWNJ => tables::ZWNJ_PROPS,
        ZWJ => tables::ZWJ_PROPS,
        DOTTED_CIRCLE => tables::DOTTED_CIRCLE_PROPS,
        _ => {
            return CharData {
                gen_cat: gc::UNASSIGNED,
                ccc: 0,
                indic_category: 0,
                indic_position: 0,
                use_category: 0,
                ignorable: false,
            }
        }
    };
    let field = |(shift, bits): (u32, u32)| (packed >> shift & ((1 << bits) - 1)) as u8;
    CharData {
        gen_cat: field(tables::GEN_CAT),
        ccc: field(tables::CCC),
        indic_category: field(tables::INDIC_CAT),
        indic_position: field(tables::INDIC_POS),
        use_category: field(tables::USE_CAT),
        ignorable: field(tables::IGNORABLE) != 0,
    }
}

/// Sets `unicode_props` from the character (_hb_glyph_info_set_unicode_props), and
/// `has_default_ignorables` when it is one.
pub fn set_unicode_props(glyph: &mut GlyphInfo, has_default_ignorables: &mut bool) {
    let cp = glyph.codepoint;
    let data = char_data(cp);
    let mut props = u16::from(data.gen_cat);
    if cp >= 0x80 {
        if data.ignorable {
            *has_default_ignorables = true;
            props |= uprops::IGNORABLE;
            props |= match cp {
                ZWNJ => uprops::CF_ZWNJ,
                ZWJ => uprops::CF_ZWJ,
                _ => 0,
            };
        }
        if gc::is_mark(data.gen_cat) {
            props |= uprops::CONTINUATION | u16::from(data.ccc) << 8;
        }
    }
    glyph.unicode_props = props;
}

/// The OpenType language systems to try for a BCP 47 language tag (the book's dc:language);
/// a zero ends them early. An unknown language selects the script's default language system.
pub fn language_tags_for(bcp47: &[u8]) -> &'static [u32] {
    let mut code = [0; 4];
    let primary = bcp47.iter().take_while(|&&c| !matches!(c, 0 | b'-' | b'_'));
    for (i, c) in primary.enumerate() {
        match code.get_mut(i) {
            Some(letter) if i < 3 => *letter = c.to_ascii_lowercase(),
            _ => return &[],
        }
    }
    match tables::LANGUAGES.iter().find(|known| known.code == code) {
        Some(known) => &known.tags,
        None => &[],
    }
}
