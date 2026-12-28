#![deny(unsafe_code)]
//! Native preview layout and the line spacing labels shared with the reader.
mod abi;
pub mod preview;
#[cfg(test)]
mod tests;
pub mod view;
pub const LINE_SPACING_LABELS: [u16; 7] = [
    xp_core::i18n::ids::STR_SPACING_0_PERCENT,
    xp_core::i18n::ids::STR_SPACING_PLUS_10_PERCENT,
    xp_core::i18n::ids::STR_SPACING_PLUS_20_PERCENT_DEFAULT,
    xp_core::i18n::ids::STR_SPACING_PLUS_30_PERCENT,
    xp_core::i18n::ids::STR_SPACING_PLUS_45_PERCENT,
    xp_core::i18n::ids::STR_SPACING_PLUS_60_PERCENT,
    xp_core::i18n::ids::STR_SPACING_PLUS_75_PERCENT,
];
