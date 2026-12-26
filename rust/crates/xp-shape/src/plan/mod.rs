#![forbid(unsafe_code)]
//! How one font shapes one script in one language: which lookups run, in which stages, with
//! which masks, and which shaper reorders between them. Mirrors HarfBuzz's
//! hb_ot_map_builder_t / hb_ot_shape_plan_t.

mod build;
pub mod filters;
mod load;

use crate::{
    categories::{IndicConfig, INDIC_CONFIGS},
    face::Face,
    list::List,
    lookup_type::{Gpos, Gsub, LayoutTable, PerTable, LAYOUT_TABLES},
    table::{search, tag, Table},
};
use core::{mem::size_of, ops::Range};
use filters::{Filters, LookupSettings};

#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum ShaperKind {
    #[default]
    Default,
    Indic,
    Use,
}

/// Work done between GSUB stages (HarfBuzz pause callbacks).
#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Pause {
    #[default]
    None,
    IndicSetupSyllables,
    IndicInitialReordering,
    IndicFinalReordering,
    UseSetupSyllables,
    UseClearSubstitutionFlags,
    UseRecordRphf,
    UseRecordPref,
    UseReorder,
}

/// Indic scripts shaped here, in Unicode block order from U+0900.
#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Script {
    #[default]
    Devanagari,
    Bengali,
    Gurmukhi,
    Gujarati,
    Oriya,
    Tamil,
    Telugu,
    Kannada,
    Malayalam,
    Sinhala,
}

/// Most lookups a plan takes per table; fonts with more are not shaped.
pub const MAX_PLANNED_LOOKUPS: usize = 4096;

#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
#[repr(C)]
pub struct PlannedLookup {
    pub index: u16,
    /// `lookup_bits`
    pub flags: u8,
    pub mask: u32,
}

pub mod lookup_bits {
    /// Skip ZWNJ when matching context.
    pub const AUTO_ZWNJ: u8 = 0x01;
    /// Skip ZWJ when matching input.
    pub const AUTO_ZWJ: u8 = 0x02;
    /// 'rand': pick alternates at random.
    pub const RANDOM: u8 = 0x04;
    /// Match within one syllable.
    pub const PER_SYLLABLE: u8 = 0x08;
}

#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
#[repr(C)]
pub struct Stage {
    /// Lookups before this index belong to this or earlier stages.
    pub last_lookup: u16,
    /// Run after the stage's lookups.
    pub pause: Pause,
}

/// Mask bits of the features that the shapers set on glyphs themselves, in the order compiled
/// plans store them (docs/file-formats.md, CPpl). 0 for a feature the font lacks.
#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
#[repr(C)]
struct FeatureMasks {
    rphf: u32,
    pref: u32,
    blwf: u32,
    abvf: u32,
    half: u32,
    pstf: u32,
    init: u32,
    isol: u32,
    medi: u32,
    fina: u32,
}

/// Mask bits of the Indic shaper's features. 0 for a feature the font lacks.
#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
#[repr(C)]
pub struct IndicMasks {
    pub rphf: u32,
    pub pref: u32,
    pub blwf: u32,
    pub abvf: u32,
    pub half: u32,
    pub pstf: u32,
    pub init: u32,
}

/// Features the Indic shaper asks "would it substitute" for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum WouldFeature {
    Rphf,
    Pref,
    Blwf,
    Pstf,
    Vatu,
}
const WOULD_COUNT: usize = 5;

/// The GSUB stage of a feature that the font lacks.
pub const NO_STAGE: u8 = 0xFF;

#[derive(Debug)]
pub struct Plan {
    pub script: Script,
    pub shaper: ShaperKind,
    /// The GSUB script tag the plan follows.
    pub chosen_script: u32,
    pub global_mask: u32,
    pub lookups: PerTable<List<PlannedLookup>>,
    pub stages: PerTable<List<Stage>>,
    pub apply_gpos: bool,
    /// No GDEF classes: guess them from Unicode.
    pub fallback_glyph_classes: bool,
    /// The shaper zeroes mark advances.
    pub zero_marks: bool,
    pub adjust_mark_positioning_when_zeroing: bool,

    // Indic shaper.
    pub indic_config: Option<&'static IndicConfig>,
    /// The font uses v1 script tags (deva, beng, ...).
    pub is_old_spec: bool,
    pub indic_masks: IndicMasks,
    /// GSUB stage of each `WouldFeature`; `NO_STAGE` when the font lacks it.
    pub would_stage: [u8; WOULD_COUNT],

    // Universal Shaping Engine.
    pub use_rphf_mask: u32,
    /// isol, init, medi, fina
    pub use_topographical_masks: [u32; 4],

    zero_context: bool,
    would: [(u16, u16); WOULD_COUNT],
    filters: PerTable<Filters>,
}

impl Default for Plan {
    fn default() -> Self {
        Self::new()
    }
}

impl Plan {
    /// An empty plan. It is safe to shape with: no lookups, no shaper.
    pub const fn new() -> Self {
        Self {
            script: Script::Devanagari,
            shaper: ShaperKind::Default,
            chosen_script: 0,
            global_mask: 0,
            lookups: PerTable {
                gsub: List::new(),
                gpos: List::new(),
            },
            stages: PerTable {
                gsub: List::new(),
                gpos: List::new(),
            },
            apply_gpos: false,
            fallback_glyph_classes: false,
            zero_marks: false,
            adjust_mark_positioning_when_zeroing: false,
            indic_config: None,
            is_old_spec: false,
            indic_masks: IndicMasks {
                rphf: 0,
                pref: 0,
                blwf: 0,
                abvf: 0,
                half: 0,
                pstf: 0,
                init: 0,
            },
            would_stage: [NO_STAGE; WOULD_COUNT],
            use_rphf_mask: 0,
            use_topographical_masks: [0; 4],
            zero_context: false,
            would: [(0, 0); WOULD_COUNT],
            filters: PerTable {
                gsub: Filters::new(),
                gpos: Filters::new(),
            },
        }
    }

    /// Plans `script` from the font's GSUB and GPOS. `language_tags` are the OpenType language
    /// systems to try, in order (up to three; a zero ends them early). False when the font has
    /// more lookups than a plan takes or the plan's memory is refused; a plan that failed to
    /// build or load is empty.
    pub fn build(&mut self, face: &Face, script: Script, language_tags: &[u32]) -> bool {
        let built = build::build(self, face, script, language_tags);
        if !built {
            *self = Self::new();
        }
        built
    }

    /// The same plan, read from the font's CPpl table, where the .cpfont converter stored it.
    /// False when the font has none for this script and language, or it is malformed.
    pub fn load(&mut self, face: &Face, script: Script, language_tags: &[u32]) -> bool {
        let loaded = load::read(self, face, script, language_tags).is_some();
        if !loaded {
            *self = Self::new();
        }
        loaded
    }

    /// Lookup settings (flags, mask, filters) of planned lookup `i` of `table`. `face` is the
    /// one the plan was made for.
    pub fn settings<'a>(
        &'a self,
        face: &'a Face,
        table: LayoutTable,
        i: usize,
    ) -> LookupSettings<'a> {
        let lookup = self.lookups[table].at(i);
        let has = |bit| lookup.flags & bit != 0;
        let (digest, subtable_digests) =
            match self.filters[table].of(face.filters(table), i, lookup.index) {
                Some((digest, subtables)) => (Some(digest), Some(subtables)),
                None => (None, None),
            };
        LookupSettings {
            digest,
            subtable_digests,
            mask: lookup.mask,
            auto_zwnj: has(lookup_bits::AUTO_ZWNJ),
            auto_zwj: has(lookup_bits::AUTO_ZWJ),
            random: has(lookup_bits::RANDOM),
            per_syllable: has(lookup_bits::PER_SYLLABLE),
        }
    }

    /// Heap the plan holds, for memory statistics.
    pub fn memory_bytes(&self) -> usize {
        LAYOUT_TABLES.iter().fold(size_of::<Self>(), |bytes, &t| {
            bytes
                + self.lookups[t].capacity() * size_of::<PlannedLookup>()
                + self.stages[t].capacity() * size_of::<Stage>()
                + self.filters[t].memory_bytes()
        })
    }

    /// The planned GSUB lookups of the stage that `feature` is applied in, for
    /// "would substitute" questions.
    pub fn would_lookups(&self, feature: WouldFeature) -> Range<usize> {
        let (start, end) = self.would[feature as usize];
        usize::from(start)..usize::from(end)
    }

    /// Whether "would substitute" questions ignore rules with context.
    pub fn zero_context(&self) -> bool {
        self.zero_context
    }

    fn set_feature_masks(&mut self, masks: &FeatureMasks) {
        let &FeatureMasks {
            rphf,
            pref,
            blwf,
            abvf,
            half,
            pstf,
            init,
            isol,
            medi,
            fina,
        } = masks;
        self.indic_masks = IndicMasks {
            rphf,
            pref,
            blwf,
            abvf,
            half,
            pstf,
            init,
        };
        self.use_rphf_mask = rphf;
        self.use_topographical_masks =
            [isol, init, medi, fina].map(|mask| if mask == self.global_mask { 0 } else { mask });
    }

    /// Everything that follows from the lookups, stages and masks: GPOS and mark handling,
    /// lookup filters and the shapers' data.
    fn finish(&mut self, face: &Face) {
        self.apply_gpos = !face.layout(Gpos).is_empty();
        self.fallback_glyph_classes = !face.has_glyph_classes();
        self.zero_marks = self.shaper != ShaperKind::Indic;
        self.adjust_mark_positioning_when_zeroing = !self.apply_gpos;
        for table in LAYOUT_TABLES {
            self.filters[table].build(face, table, &self.lookups[table]);
        }
        if self.shaper == ShaperKind::Indic {
            self.indic_config = INDIC_CONFIGS.get(self.script as usize);
            self.is_old_spec = self.chosen_script & 0xFF != u32::from(b'2');
            // "Would substitute" ignores context in new-spec fonts, except Malayalam (as
            // Uniscribe does, per HarfBuzz's data_create_indic()).
            self.zero_context = !self.is_old_spec && self.script != Script::Malayalam;
            self.would = self.would_stage.map(|stage| self.stage_lookups(stage));
        }
    }

    /// The lookups of GSUB stage `stage` (get_stage_lookups()). Stages end in order within the
    /// lookups, of which a plan has at most MAX_PLANNED_LOOKUPS.
    fn stage_lookups(&self, stage: u8) -> (u16, u16) {
        let stages = &self.stages[Gsub];
        let index = usize::from(stage);
        if stage == NO_STAGE || index > stages.len() {
            return (0, 0);
        }
        let last = |stage: &Stage| stage.last_lookup;
        let start = index
            .checked_sub(1)
            .and_then(|before| stages.get(before))
            .map_or(0, last);
        let end = stages
            .get(index)
            .map_or(self.lookups[Gsub].len() as u16, last);
        (start, end)
    }
}

/// The script and language system a plan follows in one layout table
/// (hb_ot_layout_table_select_script, hb_ot_layout_script_select_language).
#[derive(Clone, Copy, Default, Debug)]
pub struct LanguageSystem<'a> {
    pub chosen_script: u32,
    pub lang_sys: Table<'a>,
    /// Identifies the choice within the font: the matched LangSys tag, 'dflt', or 0 for the
    /// script's default LangSys. Compiled plans are keyed by it.
    pub key: u32,
}

/// OpenType script tags tried in order: Indic v3 (shaped by USE), v2, v1. Sinhala has one.
const fn script_tags(script: Script) -> [u32; 3] {
    const fn versions(letters: &[u8; 3], v1: &[u8; 4]) -> [u32; 3] {
        let [a, b, c] = *letters;
        [tag(&[a, b, c, b'3']), tag(&[a, b, c, b'2']), tag(v1)]
    }
    match script {
        Script::Devanagari => versions(b"dev", b"deva"),
        Script::Bengali => versions(b"bng", b"beng"),
        Script::Gurmukhi => versions(b"gur", b"guru"),
        Script::Gujarati => versions(b"gjr", b"gujr"),
        Script::Oriya => versions(b"ory", b"orya"),
        Script::Tamil => versions(b"tml", b"taml"),
        Script::Telugu => versions(b"tel", b"telu"),
        Script::Kannada => versions(b"knd", b"knda"),
        Script::Malayalam => versions(b"mlm", b"mlym"),
        Script::Sinhala => [tag(b"sinh"), 0, 0],
    }
}

/// The first of `tags` that a RecordList (count, then tag + offset records) has: its index
/// and the tag.
fn find_record(list: Table, tags: &[u32]) -> Option<(u32, u32)> {
    tags.iter().find_map(|&wanted| {
        if wanted == 0 {
            return None;
        }
        let order = |mid| wanted.cmp(&list.u32(2 + 6 * mid));
        search(u32::from(list.u16(0)), order).map(|index| (index, wanted))
    })
}

/// The table of record `index` of a RecordList.
fn record_offset(list: Table, index: u32) -> u32 {
    u32::from(list.u16(2 + 6 * index + 4))
}

pub fn select_language_system<'a>(
    layout: Table<'a>,
    script: Script,
    language_tags: &[u32],
) -> LanguageSystem<'a> {
    // The requested script tags, then DFLT, dflt, latn.
    let scripts = layout.offset16(4);
    let selected = find_record(scripts, &script_tags(script))
        .or_else(|| find_record(scripts, &[tag(b"DFLT"), tag(b"dflt"), tag(b"latn")]));
    let (chosen_script, script) = match selected {
        Some((index, chosen)) => (chosen, scripts.at(record_offset(scripts, index))),
        None => (0, Table::EMPTY),
    };
    // The requested language systems, then dflt, then the script's default LangSys.
    let records = script.at(2); // langSysCount + records, a RecordList
    let requested = language_tags.get(..3).unwrap_or(language_tags);
    let requested = requested.split(|&tag| tag == 0).next().unwrap_or_default();
    let selected =
        find_record(records, requested).or_else(|| find_record(records, &[tag(b"dflt")]));
    let (key, lang_sys) = match selected {
        Some((index, key)) => (key, script.at(record_offset(records, index))),
        None => (0, script.offset16(0)),
    };
    LanguageSystem {
        chosen_script,
        lang_sys,
        key,
    }
}
