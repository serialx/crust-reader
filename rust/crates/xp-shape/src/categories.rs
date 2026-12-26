#![forbid(unsafe_code)]
//! Character categories, visual positions, syllable types and per-script settings of the Indic
//! shaper and the Universal Shaping Engine, with HarfBuzz's names and values
//! (hb-ot-shaper-indic*.hh, hb-ot-shaper-use*.hh). The category names keep HarfBuzz's mixed
//! case (MPst, Repha, ...) so they read the same as the grammars they come from.
#![allow(non_upper_case_globals)]

/// Indic character categories (indic_syllable_machine_ex_*).
pub mod icat {
    pub const X: u8 = 0;
    pub const C: u8 = 1;
    pub const V: u8 = 2;
    pub const N: u8 = 3;
    pub const H: u8 = 4;
    pub const ZWNJ: u8 = 5;
    pub const ZWJ: u8 = 6;
    pub const M: u8 = 7;
    pub const SM: u8 = 8;
    pub const A: u8 = 9;
    pub const VD: u8 = 9;
    pub const PLACEHOLDER: u8 = 10;
    pub const DOTTEDCIRCLE: u8 = 11;
    pub const RS: u8 = 12;
    pub const MPst: u8 = 13;
    pub const Repha: u8 = 14;
    pub const Ra: u8 = 15;
    pub const CM: u8 = 16;
    pub const Symbol: u8 = 17;
    pub const CS: u8 = 18;
    pub const SMPst: u8 = 57;
}

/// Visual positions in an Indic syllable (ot_position_t).
pub mod ipos {
    pub const START: u8 = 0;
    pub const RA_TO_BECOME_REPH: u8 = 1;
    pub const PRE_M: u8 = 2;
    pub const PRE_C: u8 = 3;
    pub const BASE_C: u8 = 4;
    pub const AFTER_MAIN: u8 = 5;
    pub const ABOVE_C: u8 = 6;
    pub const BEFORE_SUB: u8 = 7;
    pub const BELOW_C: u8 = 8;
    pub const AFTER_SUB: u8 = 9;
    pub const BEFORE_POST: u8 = 10;
    pub const POST_C: u8 = 11;
    pub const AFTER_POST: u8 = 12;
    pub const SMVD: u8 = 13;
    pub const END: u8 = 14;
}

/// Indic syllable types (indic_syllable_type_t).
pub mod isyl {
    pub const CONSONANT: u8 = 0;
    pub const VOWEL: u8 = 1;
    pub const STANDALONE: u8 = 2;
    pub const SYMBOL: u8 = 3;
    pub const BROKEN: u8 = 4;
    pub const NON_INDIC: u8 = 5;
}

/// USE categories (use_syllable_machine_ex_*).
pub mod ucat {
    pub const O: u8 = 0;
    pub const B: u8 = 1;
    pub const N: u8 = 4;
    pub const GB: u8 = 5;
    pub const CGJ: u8 = 6;
    pub const SUB: u8 = 11;
    pub const H: u8 = 12;
    pub const HN: u8 = 13;
    pub const ZWNJ: u8 = 14;
    pub const WJ: u8 = 16;
    pub const R: u8 = 18;
    pub const VPre: u8 = 22;
    pub const VMPre: u8 = 23;
    pub const FAbv: u8 = 24;
    pub const FBlw: u8 = 25;
    pub const FPst: u8 = 26;
    pub const MAbv: u8 = 27;
    pub const MBlw: u8 = 28;
    pub const MPst: u8 = 29;
    pub const MPre: u8 = 30;
    pub const CMAbv: u8 = 31;
    pub const CMBlw: u8 = 32;
    pub const VAbv: u8 = 33;
    pub const VBlw: u8 = 34;
    pub const VPst: u8 = 35;
    pub const VMAbv: u8 = 37;
    pub const VMBlw: u8 = 38;
    pub const VMPst: u8 = 39;
    pub const SMAbv: u8 = 41;
    pub const SMBlw: u8 = 42;
    pub const CS: u8 = 43;
    pub const IS: u8 = 44;
    pub const FMAbv: u8 = 45;
    pub const FMBlw: u8 = 46;
    pub const FMPst: u8 = 47;
    pub const Sk: u8 = 48;
    pub const G: u8 = 49;
    pub const J: u8 = 50;
    pub const SB: u8 = 51;
    pub const SE: u8 = 52;
    pub const HVM: u8 = 53;
    pub const HM: u8 = 54;
    pub const HR: u8 = 55;
    pub const RK: u8 = 56;
}

/// USE syllable types (use_syllable_type_t).
pub mod usyl {
    pub const VIRAMA_TERMINATED: u8 = 0;
    pub const SAKOT_TERMINATED: u8 = 1;
    pub const STANDARD: u8 = 2;
    pub const NUMBER_JOINER_TERMINATED: u8 = 3;
    pub const NUMERAL: u8 = 4;
    pub const SYMBOL: u8 = 5;
    pub const HIEROGLYPH: u8 = 6;
    pub const BROKEN: u8 = 7;
    pub const NON_CLUSTER: u8 = 8;
}

/// How a font forms reph.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum RephMode {
    /// Ra,H forms reph.
    Implicit,
    /// Ra,H,ZWJ forms reph.
    Explicit,
    /// Reph is encoded (Malayalam dot reph) and reordered.
    LogRepha,
}

/// Where below-base forms are.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum BlwfMode {
    /// Before and after the base.
    PreAndPost,
    /// Only after the base.
    PostOnly,
}

/// How an Indic script forms reph and below-base forms (indic_config_t).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(C)]
pub struct IndicConfig {
    pub virama: u32,
    /// The `ipos` position reph moves to.
    pub reph_pos: u8,
    pub reph_mode: RephMode,
    pub blwf_mode: BlwfMode,
}

const fn config(
    virama: u32,
    reph_pos: u8,
    reph_mode: RephMode,
    blwf_mode: BlwfMode,
) -> IndicConfig {
    IndicConfig {
        virama,
        reph_pos,
        reph_mode,
        blwf_mode,
    }
}

/// Per script, in Unicode block order from Devanagari to Malayalam. (Sinhala always shapes
/// with the Universal Shaping Engine.)
#[rustfmt::skip]
pub static INDIC_CONFIGS: [IndicConfig; 9] = [
    config(0x094D, ipos::BEFORE_POST, RephMode::Implicit, BlwfMode::PreAndPost), // Devanagari
    config(0x09CD, ipos::AFTER_SUB, RephMode::Implicit, BlwfMode::PreAndPost), // Bengali
    config(0x0A4D, ipos::BEFORE_SUB, RephMode::Implicit, BlwfMode::PreAndPost), // Gurmukhi
    config(0x0ACD, ipos::BEFORE_POST, RephMode::Implicit, BlwfMode::PreAndPost), // Gujarati
    config(0x0B4D, ipos::AFTER_MAIN, RephMode::Implicit, BlwfMode::PreAndPost), // Oriya
    config(0x0BCD, ipos::AFTER_POST, RephMode::Implicit, BlwfMode::PreAndPost), // Tamil
    config(0x0C4D, ipos::AFTER_POST, RephMode::Explicit, BlwfMode::PostOnly), // Telugu
    config(0x0CCD, ipos::AFTER_POST, RephMode::Implicit, BlwfMode::PostOnly), // Kannada
    config(0x0D4D, ipos::AFTER_MAIN, RephMode::LogRepha, BlwfMode::PreAndPost), // Malayalam
];
