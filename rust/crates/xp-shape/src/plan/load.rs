#![forbid(unsafe_code)]
//! Reads a compiled plan (docs/file-formats.md, CPpl).

use super::{
    select_language_system, FeatureMasks, Pause, Plan, PlannedLookup, Script, ShaperKind, Stage,
    MAX_PLANNED_LOOKUPS,
};
use crate::{
    categories::INDIC_CONFIGS,
    face::Face,
    heap::heap_available,
    lookup_type::{Gpos, Gsub, LayoutTable, LAYOUT_TABLES},
};
use core::mem::size_of;

const VERSION: u16 = 1;
const HEADER_BYTES: u32 = 4;
const RECORD_BYTES: u32 = 14; // script u8, reserved u8, GSUB key u32, GPOS key u32, offset u32
const MASKS: u32 = 12; // after chosenScript u32, shaper u8, reserved u8[3], globalMask u32
const WOULD_STAGES: u32 = MASKS + 4 * 10;
const TABLES: u32 = WOULD_STAGES + 8; // wouldStage u8[5], reserved u8[3]
const STAGE_BYTES: u32 = 4; // lastLookup u16, pause u8, reserved u8
const LOOKUP_BYTES: u32 = 8; // index u16, flags u8, reserved u8, mask u32

/// The pause stored as `value`, if a stage may run it: as the planner emits them, Indic
/// pauses only in Indic plans and USE pauses only in USE plans, both after GSUB stages. Other
/// pauses would run a shaper's code without its data.
fn pause(shaper: ShaperKind, table: LayoutTable, value: u8) -> Option<Pause> {
    let (pause, owner) = match value {
        0 => return Some(Pause::None),
        1 => (Pause::IndicSetupSyllables, ShaperKind::Indic),
        2 => (Pause::IndicInitialReordering, ShaperKind::Indic),
        3 => (Pause::IndicFinalReordering, ShaperKind::Indic),
        4 => (Pause::UseSetupSyllables, ShaperKind::Use),
        5 => (Pause::UseClearSubstitutionFlags, ShaperKind::Use),
        6 => (Pause::UseRecordRphf, ShaperKind::Use),
        7 => (Pause::UseRecordPref, ShaperKind::Use),
        8 => (Pause::UseReorder, ShaperKind::Use),
        _ => return None,
    };
    (table == Gsub && shaper == owner).then_some(pause)
}

/// `None` when anything is missing or malformed; the plan is then incomplete.
pub(super) fn read(
    plan: &mut Plan,
    face: &Face,
    script: Script,
    language_tags: &[u32],
) -> Option<()> {
    let compiled = face.compiled_plans();
    if compiled.u16(0) != VERSION {
        return None;
    }
    let key = |table| select_language_system(face.layout(table), script, language_tags).key;
    let (gsub_key, gpos_key) = (key(Gsub), key(Gpos));
    let body = (0..u32::from(compiled.u16(2)))
        .map(|i| HEADER_BYTES + RECORD_BYTES * i)
        .filter(|&record| {
            compiled.u8(record) == script as u8
                && compiled.u32(record + 2) == gsub_key
                && compiled.u32(record + 6) == gpos_key
        })
        .map(|record| compiled.offset32(record + 10))
        .find(|body| !body.is_empty())?;

    let shaper = match body.u8(4) {
        0 => ShaperKind::Default,
        // There is no configuration for Sinhala, which shapes with USE.
        1 if (script as usize) < INDIC_CONFIGS.len() => ShaperKind::Indic,
        2 => ShaperKind::Use,
        _ => return None,
    };
    plan.script = script;
    plan.chosen_script = body.u32(0);
    plan.shaper = shaper;
    plan.global_mask = body.u32(8);
    let mask = |i: u32| body.u32(MASKS + 4 * i);
    plan.set_feature_masks(&FeatureMasks {
        rphf: mask(0),
        pref: mask(1),
        blwf: mask(2),
        abvf: mask(3),
        half: mask(4),
        pstf: mask(5),
        init: mask(6),
        isol: mask(7),
        medi: mask(8),
        fina: mask(9),
    });
    for (stage, at) in plan.would_stage.iter_mut().zip(WOULD_STAGES..) {
        *stage = body.u8(at);
    }

    let mut at = TABLES;
    for table in LAYOUT_TABLES {
        let stage_count = body.u16(at);
        let lookup_count = body.u16(at + 2);
        at += 4;
        let bytes = u32::from(stage_count) * STAGE_BYTES + u32::from(lookup_count) * LOOKUP_BYTES;
        if usize::from(lookup_count) > MAX_PLANNED_LOOKUPS || !body.has(at, bytes) {
            return None;
        }
        let heap = usize::from(lookup_count) * size_of::<PlannedLookup>()
            + usize::from(stage_count) * size_of::<Stage>();
        let stages = &mut plan.stages[table];
        let lookups = &mut plan.lookups[table];
        stages.clear();
        lookups.clear();
        if !heap_available(heap)
            || !stages.reserve(usize::from(stage_count))
            || !lookups.reserve(usize::from(lookup_count))
        {
            return None;
        }
        let mut previous = 0;
        for _ in 0..stage_count {
            let last_lookup = body.u16(at);
            let pause = pause(shaper, table, body.u8(at + 2))?;
            if last_lookup < previous || last_lookup > lookup_count {
                return None;
            }
            stages.push(Stage { last_lookup, pause });
            previous = last_lookup;
            at += STAGE_BYTES;
        }
        let known = face.lookup_count(table);
        for _ in 0..lookup_count {
            let index = body.u16(at);
            if index >= known {
                return None;
            }
            lookups.push(PlannedLookup {
                index,
                flags: body.u8(at + 2),
                mask: body.u32(at + 4),
            });
            at += LOOKUP_BYTES;
        }
    }
    plan.finish(face);
    Some(())
}
