#![forbid(unsafe_code)]
//! Plans a script from the font's GSUB and GPOS (hb_ot_map_builder_t).

use super::{
    filters::MAX_FEATURE_VALUE, lookup_bits, select_language_system, FeatureMasks, LanguageSystem,
    Pause, Plan, PlannedLookup, Script, ShaperKind, Stage, MAX_PLANNED_LOOKUPS, NO_STAGE,
};
use crate::{
    face::Face,
    heap::heap_available,
    list::List,
    lookup_type::{Gpos, Gsub, LayoutTable, PerTable, LAYOUT_TABLES},
    sort::stable_sort,
    table::{tag, Table},
};
use core::mem::size_of;

const NOT_FOUND: u16 = 0xFFFF;
const GLOBAL_BIT_SHIFT: u32 = 31;
const GLOBAL_BIT_MASK: u32 = 1 << GLOBAL_BIT_SHIFT;
/// Feature bits start where HarfBuzz's do (it keeps three glyph flags below them), so fonts
/// run out of mask bits exactly as they would in HarfBuzz.
const FIRST_FEATURE_BIT: u32 = 4;

/// Feature flags (hb_ot_map_feature_flags_t).
mod ff {
    pub const GLOBAL: u8 = 0x01;
    pub const HAS_FALLBACK: u8 = 0x02;
    pub const MANUAL_ZWNJ: u8 = 0x04;
    pub const MANUAL_ZWJ: u8 = 0x08;
    pub const MANUAL_JOINERS: u8 = MANUAL_ZWNJ | MANUAL_ZWJ;
    pub const RANDOM: u8 = 0x20;
    pub const PER_SYLLABLE: u8 = 0x40;
}

fn feature_tag(layout: Table, index: u16) -> u32 {
    let features = layout.offset16(6);
    if index >= features.u16(0) {
        return 0;
    }
    features.u32(2 + 6 * u32::from(index))
}

/// Condition tables one FeatureVariations table may have evaluated. Records and conditions
/// can share subtrees, so a small table could otherwise ask for exponential work; HarfBuzz's
/// sanitizer rejects such a table, and here no record's conditions hold once the budget is
/// spent.
const MAX_CONDITION_EVALUATIONS: i32 = 4096;

/// A FeatureVariations condition at the default instance (every normalized axis coordinate
/// 0), as HarfBuzz evaluates it when no variations are set.
fn condition_holds(condition: Table, budget: &mut i32, depth: u8) -> bool {
    if depth > 8 {
        return false;
    }
    *budget -= 1;
    if *budget < 0 {
        return false;
    }
    match condition.u16(0) {
        // Axis range.
        1 => condition.s16(4) <= 0 && 0 <= condition.s16(6),
        // Value: the default plus a variation delta, which is zero here.
        2 => condition.s16(2) > 0,
        // And, or.
        kind @ (3 | 4) => {
            let is_and = kind == 3;
            for i in 0..u32::from(condition.u8(2)) {
                let part = condition.at(condition.u24(3 + 3 * i));
                let holds = condition_holds(part, budget, depth + 1);
                if is_and != holds {
                    return holds;
                }
            }
            is_and
        }
        // Negate.
        5 => !condition_holds(condition.at(condition.u24(2)), budget, depth + 1),
        _ => false,
    }
}

/// The FeatureTableSubstitution of the first FeatureVariations record whose conditions hold
/// at the default instance; empty when none does.
fn default_feature_substitution<'a>(layout: Table<'a>) -> Table<'a> {
    if layout.u16(2) < 1 {
        return Table::EMPTY;
    }
    let variations = layout.offset32(10);
    let mut budget = MAX_CONDITION_EVALUATIONS;
    for i in 0..variations.u32(4) {
        // A damaged count can take the offset past 32 bits, where it wraps.
        let record = i.wrapping_mul(8).wrapping_add(8);
        let set = variations.offset32(record);
        let all = (0..u32::from(set.u16(0)))
            .all(|c| condition_holds(set.offset32(2 + 4 * c), &mut budget, 0));
        if budget < 0 {
            return Table::EMPTY;
        }
        if all {
            return variations.offset32(record.wrapping_add(4));
        }
    }
    Table::EMPTY
}

/// The Feature table of `index`, as substituted at the default instance.
fn feature_table<'a>(layout: Table<'a>, substitution: Table<'a>, index: u16) -> Table<'a> {
    let mut records = (0..u32::from(substitution.u16(4))).map(|i| 6 + 6 * i);
    if let Some(record) = records.find(|&record| substitution.u16(record) == index) {
        return substitution.offset32(record + 2);
    }
    let features = layout.offset16(6);
    if index >= features.u16(0) {
        return Table::EMPTY;
    }
    features.offset16(2 + 6 * u32::from(index) + 4)
}

/// A requested feature.
#[derive(Clone, Copy, Default)]
struct Info {
    tag: u32,
    seq: u8, // request order, for a stable sort
    max_value: u8,
    flags: u8,
    default_value: u8,
    stage: PerTable<u8>,
}

/// Room for the features any shaper requests: 9 before the shaper's, 22 of USE, 16 after.
const MAX_FEATURES: usize = 48;
/// Room for the GSUB stages any shaper asks for: 18 of the Indic shaper.
const MAX_GSUB_STAGES: usize = 20;

/// hb_ot_map_builder_t's feature list: features in the order the shaper requests them, and
/// the GSUB stages (runs of lookups between pauses). GPOS has one stage.
struct FeatureBuilder {
    infos: List<Info>,
    pauses: [Pause; MAX_GSUB_STAGES],
    stages: u8,
    /// Everything requested so far had room.
    complete: bool,
}

impl FeatureBuilder {
    fn new() -> Self {
        let mut infos = List::new();
        let complete = infos.reserve(MAX_FEATURES);
        Self {
            infos,
            pauses: [Pause::None; MAX_GSUB_STAGES],
            stages: 0,
            complete,
        }
    }

    fn add_value(&mut self, tag: &[u8; 4], flags: u8, value: u8) {
        self.complete &= self.infos.push(Info {
            tag: crate::table::tag(tag),
            seq: self.infos.len() as u8 + 1,
            max_value: value,
            flags,
            default_value: if flags & ff::GLOBAL != 0 { value } else { 0 },
            stage: PerTable {
                gsub: self.stages,
                gpos: 0,
            },
        });
    }

    fn add(&mut self, tag: &[u8; 4], flags: u8) {
        self.add_value(tag, flags, 1);
    }

    fn enable(&mut self, tag: &[u8; 4], flags: u8) {
        self.add(tag, flags | ff::GLOBAL);
    }

    fn pause(&mut self, pause: Pause) {
        match self.pauses.get_mut(usize::from(self.stages)) {
            Some(slot) => {
                *slot = pause;
                self.stages += 1;
            }
            None => self.complete = false,
        }
    }

    /// The pauses after the stages of `table`.
    fn pauses(&self, table: LayoutTable) -> &[Pause] {
        match table {
            Gsub => self
                .pauses
                .get(..usize::from(self.stages))
                .unwrap_or_default(),
            Gpos => &[Pause::None],
        }
    }

    /// Merges repeated features (the earliest stage wins; a non-global request makes the
    /// feature non-global). Without shaper features the list is not sorted: HarfBuzz sorts
    /// only after merging then.
    fn sort_and_merge(&mut self, is_simple: bool) {
        if !is_simple {
            stable_sort(&mut self.infos, |a, b| (a.tag, a.seq) < (b.tag, b.seq));
        }
        merge(
            &mut self.infos,
            0,
            |a, b| a.tag == b.tag,
            |first, next| {
                if next.flags & ff::GLOBAL != 0 {
                    first.flags |= ff::GLOBAL;
                    first.max_value = next.max_value;
                    first.default_value = next.default_value;
                } else {
                    first.flags &= !ff::GLOBAL;
                    first.max_value = first.max_value.max(next.max_value);
                }
                first.flags |= next.flags & ff::HAS_FALLBACK;
                first.stage.gsub = first.stage.gsub.min(next.stage.gsub);
            },
        );
    }
}

/// Merges runs of the same item, from `start` on, into the first item of each run.
fn merge<T: Copy>(
    list: &mut List<T>,
    start: usize,
    same: impl Fn(&T, &T) -> bool,
    unite: impl Fn(&mut T, &T),
) {
    let Some(&(mut first)) = list.get(start) else {
        return;
    };
    let mut kept = start;
    let mut i = start + 1;
    while let Some(&next) = list.get(i) {
        if same(&first, &next) {
            unite(&mut first, &next);
        } else {
            list.set(kept, first);
            kept += 1;
            first = next;
        }
        i += 1;
    }
    list.set(kept, first);
    list.truncate(kept + 1);
}

/// hb_ot_shape_collect_features(), before the shaper's features. frac/numr/dnom and the
/// private Harf/HARF/Buzz/BUZZ tags do nothing for Indic text; they are requested because
/// HarfBuzz requests them, which fixes the stage and mask bit of every other feature.
fn collect_default_features(b: &mut FeatureBuilder) {
    b.enable(b"rvrn", 0);
    b.pause(Pause::None);
    b.enable(b"ltra", 0);
    b.enable(b"ltrm", 0);
    b.add(b"frac", 0);
    b.add(b"numr", 0);
    b.add(b"dnom", 0);
    b.add_value(b"rand", ff::GLOBAL | ff::RANDOM, MAX_FEATURE_VALUE);
    b.enable(b"Harf", 0);
    b.enable(b"HARF", 0);
}

/// The common and horizontal features, after the shaper's.
fn collect_common_features(b: &mut FeatureBuilder) {
    for (tag, flags) in [
        (b"Buzz", 0),
        (b"BUZZ", 0),
        (b"abvm", 0),
        (b"blwm", 0),
        (b"ccmp", 0),
        (b"locl", 0),
        (b"mark", ff::MANUAL_JOINERS),
        (b"mkmk", ff::MANUAL_JOINERS),
        (b"rlig", 0),
        (b"calt", 0),
        (b"clig", 0),
        (b"curs", 0),
        (b"dist", 0),
        (b"kern", ff::HAS_FALLBACK),
        (b"liga", 0),
        (b"rclt", 0),
    ] {
        b.enable(tag, flags);
    }
}

/// collect_features_indic(): each basic feature in its own stage, then the presentation
/// features after final reordering.
fn collect_indic_features(b: &mut FeatureBuilder) {
    const OWN: u8 = ff::MANUAL_JOINERS | ff::PER_SYLLABLE;
    const GLOBAL: u8 = OWN | ff::GLOBAL;
    b.pause(Pause::IndicSetupSyllables);
    b.enable(b"locl", ff::PER_SYLLABLE);
    b.enable(b"ccmp", ff::PER_SYLLABLE);
    b.pause(Pause::IndicInitialReordering);
    for (tag, flags) in [
        (b"nukt", GLOBAL),
        (b"akhn", GLOBAL),
        (b"rphf", OWN),
        (b"rkrf", GLOBAL),
        (b"pref", OWN),
        (b"blwf", OWN),
        (b"abvf", OWN),
        (b"half", OWN),
        (b"pstf", OWN),
        (b"vatu", GLOBAL),
        (b"cjct", GLOBAL),
    ] {
        b.add(tag, flags);
        b.pause(Pause::None);
    }
    b.pause(Pause::IndicFinalReordering);
    b.add(b"init", OWN);
    for tag in [b"pres", b"abvs", b"blws", b"psts", b"haln"] {
        b.add(tag, GLOBAL);
    }
}

/// override_features_indic(): no 'liga', and a final GSUB stage (HarfBuzz frees the syllable
/// data there; no per-syllable lookup runs after it).
fn override_indic_features(b: &mut FeatureBuilder) {
    b.add_value(b"liga", ff::GLOBAL, 0);
    b.pause(Pause::None);
}

/// collect_features_use().
fn collect_use_features(b: &mut FeatureBuilder) {
    const OWN: u8 = ff::MANUAL_ZWJ | ff::PER_SYLLABLE;
    b.pause(Pause::UseSetupSyllables);
    b.enable(b"locl", ff::PER_SYLLABLE);
    b.enable(b"ccmp", ff::PER_SYLLABLE);
    b.enable(b"nukt", ff::PER_SYLLABLE);
    b.enable(b"akhn", OWN);
    b.pause(Pause::UseClearSubstitutionFlags);
    b.add(b"rphf", OWN);
    b.pause(Pause::UseRecordRphf);
    b.pause(Pause::UseClearSubstitutionFlags);
    b.enable(b"pref", OWN);
    b.pause(Pause::UseRecordPref);
    for tag in [
        b"rkrf", b"abvf", b"blwf", b"half", b"pstf", b"vatu", b"cjct",
    ] {
        b.enable(tag, OWN);
    }
    b.pause(Pause::UseReorder);
    b.pause(Pause::None); // HarfBuzz frees the syllable data here
    for tag in [b"isol", b"init", b"medi", b"fina"] {
        b.add(tag, 0);
    }
    b.pause(Pause::None);
    for tag in [b"abvs", b"blws", b"haln", b"pres", b"psts"] {
        b.enable(tag, ff::MANUAL_ZWJ);
    }
}

/// What a plan follows in one layout table.
#[derive(Clone, Copy, Default)]
struct TableSystem<'a> {
    ls: LanguageSystem<'a>,
    /// The language system's required feature, or `NOT_FOUND`.
    required_index: u16,
    required_tag: u32,
    required_stage: u8,
}

/// A requested feature that the font has.
#[derive(Clone, Copy, Default)]
struct FeatureMap {
    tag: u32,
    index: PerTable<u16>, // feature index, or `NOT_FOUND`
    stage: PerTable<u8>,
    lookup_flags: u8,
    shift: u8,
    mask: u32,
}

/// hb_ot_map_builder_t::compile() for one script and language: which requested features the
/// font has, their mask bits, and each stage's lookups.
pub(super) fn build(plan: &mut Plan, face: &Face, script: Script, language_tags: &[u32]) -> bool {
    let system = |table| {
        let layout = face.layout(table);
        let ls = select_language_system(layout, script, language_tags);
        let required_index = if ls.lang_sys.is_empty() {
            NOT_FOUND
        } else {
            ls.lang_sys.u16(2)
        };
        let required_tag = if required_index == NOT_FOUND {
            0
        } else {
            feature_tag(layout, required_index)
        };
        TableSystem {
            ls,
            required_index,
            required_tag,
            required_stage: 0,
        }
    };
    let mut systems = PerTable {
        gsub: system(Gsub),
        gpos: system(Gpos),
    };
    plan.script = script;
    plan.chosen_script = systems.gsub.ls.chosen_script;
    plan.shaper = choose_shaper(script, plan.chosen_script);

    let mut builder = FeatureBuilder::new();
    collect_default_features(&mut builder);
    match plan.shaper {
        ShaperKind::Default => {}
        ShaperKind::Indic => collect_indic_features(&mut builder),
        ShaperKind::Use => collect_use_features(&mut builder),
    }
    collect_common_features(&mut builder);
    if plan.shaper == ShaperKind::Indic {
        override_indic_features(&mut builder);
    }
    let is_simple = plan.shaper == ShaperKind::Default;
    builder.sort_and_merge(is_simple);

    let mut features = List::new();
    if !builder.complete || !features.reserve(builder.infos.len()) {
        return false;
    }
    map_features(plan, face, &builder.infos, &mut systems, &mut features);
    if is_simple {
        stable_sort(&mut features, |a, b| a.tag < b.tag);
    }
    builder.pause(Pause::None);
    if !builder.complete || !plan_lookups(plan, face, &builder, &systems, &features) {
        return false;
    }

    // Bit value of a feature in glyph masks; 0 when the font lacks it.
    let mask = |wanted: &[u8; 4]| {
        let feature = features.iter().find(|f| f.tag == tag(wanted));
        feature.map_or(0, |f| 1u32.wrapping_shl(u32::from(f.shift)) & f.mask)
    };
    plan.set_feature_masks(&FeatureMasks {
        rphf: mask(b"rphf"),
        pref: mask(b"pref"),
        blwf: mask(b"blwf"),
        abvf: mask(b"abvf"),
        half: mask(b"half"),
        pstf: mask(b"pstf"),
        init: mask(b"init"),
        isol: mask(b"isol"),
        medi: mask(b"medi"),
        fina: mask(b"fina"),
    });
    plan.would_stage = [b"rphf", b"pref", b"blwf", b"pstf", b"vatu"].map(|wanted| {
        let feature = features.iter().rfind(|f| f.tag == tag(wanted));
        feature.map_or(NO_STAGE, |f| f.stage.gsub)
    });
    plan.finish(face);
    true
}

/// hb_ot_shaper_categorize().
fn choose_shaper(script: Script, chosen: u32) -> ShaperKind {
    if chosen == tag(b"DFLT") || chosen == tag(b"latn") {
        ShaperKind::Default
    } else if script == Script::Sinhala || chosen & 0xFF == u32::from(b'3') {
        ShaperKind::Use
    } else {
        ShaperKind::Indic
    }
}

/// First half: which requested features the font has, and the mask bits each gets.
fn map_features(
    plan: &mut Plan,
    face: &Face,
    infos: &[Info],
    systems: &mut PerTable<TableSystem>,
    features: &mut List<FeatureMap>,
) {
    plan.global_mask = GLOBAL_BIT_MASK;
    let mut next_bit = FIRST_FEATURE_BIT;
    for info in infos {
        let has = |flag| info.flags & flag != 0;
        let uses_global_bit = has(ff::GLOBAL) && info.max_value == 1;
        let bits_needed = if uses_global_bit {
            0
        } else {
            u8::BITS - info.max_value.leading_zeros()
        };
        if info.max_value == 0 || next_bit + bits_needed >= GLOBAL_BIT_SHIFT {
            continue; // disabled, or out of bits
        }
        let mut index = PerTable::default();
        for table in LAYOUT_TABLES {
            let system = &mut systems[table];
            if system.required_tag == info.tag {
                system.required_stage = info.stage[table];
            }
            // The language system's features; earlier entries win.
            let lang_sys = system.ls.lang_sys;
            index[table] = (0..u32::from(lang_sys.u16(4)))
                .map(|i| lang_sys.u16(6 + 2 * i))
                .find(|&index| feature_tag(face.layout(table), index) == info.tag)
                .unwrap_or(NOT_FOUND);
        }
        if index.gsub == NOT_FOUND && index.gpos == NOT_FOUND && !has(ff::HAS_FALLBACK) {
            continue;
        }
        let when = |on, flag| if on { flag } else { 0 };
        let (shift, mask) = if uses_global_bit {
            (GLOBAL_BIT_SHIFT, GLOBAL_BIT_MASK)
        } else {
            let shift = next_bit;
            let mask = (1 << (next_bit + bits_needed)) - (1 << next_bit);
            next_bit += bits_needed;
            plan.global_mask |= u32::from(info.default_value) << shift & mask;
            (shift, mask)
        };
        features.push(FeatureMap {
            tag: info.tag,
            index,
            stage: info.stage,
            lookup_flags: when(!has(ff::MANUAL_ZWNJ), lookup_bits::AUTO_ZWNJ)
                | when(!has(ff::MANUAL_ZWJ), lookup_bits::AUTO_ZWJ)
                | when(has(ff::RANDOM), lookup_bits::RANDOM)
                | when(has(ff::PER_SYLLABLE), lookup_bits::PER_SYLLABLE),
            shift: shift as u8,
            mask,
        });
    }
}

/// Second half: each stage's lookups, sorted by index with duplicates merged.
fn plan_lookups(
    plan: &mut Plan,
    face: &Face,
    builder: &FeatureBuilder,
    systems: &PerTable<TableSystem>,
    features: &[FeatureMap],
) -> bool {
    const JOINERS: u8 = lookup_bits::AUTO_ZWNJ | lookup_bits::AUTO_ZWJ;
    for table in LAYOUT_TABLES {
        let layout = face.layout(table);
        let substitution = default_feature_substitution(layout);
        let lookup_count = face.lookup_count(table);
        let feature_lookups = |index| {
            if index == NOT_FOUND {
                Table::EMPTY
            } else {
                feature_table(layout, substitution, index)
            }
        };
        let system = &systems[table];
        let pauses = builder.pauses(table);

        // Reserve for every lookup the features list, so the list never grows.
        let count = |index| usize::from(feature_lookups(index).u16(2));
        let total = features
            .iter()
            .fold(count(system.required_index), |total, feature| {
                total + count(feature.index[table])
            });
        if total > MAX_PLANNED_LOOKUPS
            || !heap_available(
                total * size_of::<PlannedLookup>() + pauses.len() * size_of::<Stage>(),
            )
        {
            return false;
        }
        let list = &mut plan.lookups[table];
        let stages = &mut plan.stages[table];
        list.clear();
        stages.clear();
        if !list.reserve(total) || !stages.reserve(pauses.len()) {
            return false;
        }

        let add = |list: &mut List<PlannedLookup>, index, mask, flags| {
            let feature = feature_lookups(index);
            for i in 0..u32::from(feature.u16(2)) {
                let index = feature.u16(4 + 2 * i);
                if index < lookup_count {
                    list.push(PlannedLookup { index, flags, mask });
                }
            }
        };
        for (stage, &pause) in (0u8..).zip(pauses) {
            let start = list.len();
            if system.required_index != NOT_FOUND && system.required_stage == stage {
                add(list, system.required_index, GLOBAL_BIT_MASK, JOINERS);
            }
            for feature in features.iter().filter(|f| f.stage[table] == stage) {
                add(
                    list,
                    feature.index[table],
                    feature.mask,
                    feature.lookup_flags,
                );
            }
            if let Some(added) = list.get_mut(start..) {
                stable_sort(added, |a, b| a.index < b.index);
            }
            // A lookup in several features: masks unite, auto-joiner flags must all agree,
            // random and per-syllable keep the first.
            merge(
                list,
                start,
                |a, b| a.index == b.index,
                |first, next| {
                    first.mask |= next.mask;
                    first.flags &= next.flags | !JOINERS;
                },
            );
            stages.push(Stage {
                last_lookup: list.len() as u16,
                pause,
            });
        }
    }
    true
}
