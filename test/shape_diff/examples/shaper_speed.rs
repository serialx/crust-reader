//! Times the shaping sequence without its lookups in both shapers, compiled for size as in the
//! firmware (`--release`): characters to glyphs, then the script shaper's own work. Both ask
//! the C++ code whether a lookup would substitute. Each number is the fastest of 31 rounds.
//!
//!   cargo run --release --example shaper_speed

#[path = "../tests/shaper_support/mod.rs"]
mod shaper_support;

use shape_diff::{layout_fonts, CxxBuffer, CxxPlan, Rng, SCRIPTS};
use shaper_support::*;
use std::{hint::black_box, time::Instant};
use xp_shape::{
    buffer::{Buffer, RunContext},
    plan::{Pause, Plan, Script, ShaperKind},
    shaper,
};

const INDIC: [Pause; 3] = [
    Pause::IndicSetupSyllables,
    Pause::IndicInitialReordering,
    Pause::IndicFinalReordering,
];
const USE: [Pause; 5] = [
    Pause::UseSetupSyllables,
    Pause::UseClearSubstitutionFlags,
    Pause::UseRecordRphf,
    Pause::UseRecordPref,
    Pause::UseReorder,
];

fn main() {
    let rng = Rng::new(1);
    for (font, script) in [
        ("Devanagari", Script::Devanagari),
        ("Bengali", Script::Bengali),
        ("Tamil", Script::Tamil),
        ("Sinhala", Script::Sinhala),
    ] {
        let fonts = layout_fonts();
        let font = fonts.iter().find(|f| f.name.contains(font)).unwrap();
        let faces = Faces::new(&font.bytes).unwrap();
        let (plan, cxx_plan): (Plan, CxxPlan) = faces.plans(script, &[0; 4]).unwrap();
        let lookups = CxxLookups::new(&faces.cxx);
        let pauses: &[Pause] = match plan.shaper {
            ShaperKind::Default => &[],
            ShaperKind::Indic => &INDIC,
            ShaperKind::Use => &USE,
        };
        let letters = &letters()[SCRIPTS.iter().position(|&s| s == script).unwrap()];
        // Words of about ten characters.
        let syllables = letters.syllables();
        let words: Vec<Vec<u32>> = (0..2_000)
            .map(|_| {
                (0..4)
                    .flat_map(|_| &syllables[rng.below(syllables.len())])
                    .copied()
                    .collect()
            })
            .collect();
        let (mut rust, mut cxx) = (Buffer::new(), CxxBuffer::new());
        for with_pauses in [false, true] {
            let pauses = if with_pauses { pauses } else { &[] };
            let mut times = [Vec::new(), Vec::new()];
            for _ in 0..31 {
                let start = Instant::now();
                for word in &words {
                    let (face, plan) = (faces.cxx.as_ptr(), cxx_plan.as_ptr());
                    let (text, count) = (word.as_ptr(), word.len() as u32);
                    unsafe { shaper_before_lookups(face, plan, text, count, cxx.as_ptr()) };
                    for &pause in pauses {
                        unsafe { shaper_run_pause(pause as u8, face, plan, cxx.as_ptr()) };
                    }
                }
                times[0].push(start.elapsed());
                let start = Instant::now();
                for word in &words {
                    let (face, buffer) = (&faces.rust, &mut rust);
                    assert!(buffer.prepare(word.len() * 2 + 16));
                    shaper::before_lookups(face, &plan, word, buffer, RunContext::default());
                    for &pause in pauses {
                        shaper::run_pause(pause, &lookups, face, &plan, buffer);
                    }
                }
                times[1].push(start.elapsed());
            }
            black_box((&rust, &cxx));
            // The fastest round: other programs on the machine only ever add time.
            let [cxx, rust] = times
                .map(|times| times.iter().min().unwrap().as_secs_f64() * 1e9 / words.len() as f64);
            println!(
                "{:10} {:28} C++ {cxx:7.0} ns/word   Rust {rust:7.0} ns/word   {:+.1} %",
                format!("{script:?}"),
                if with_pauses {
                    "and syllables, reordering"
                } else {
                    "characters to glyphs"
                },
                (rust / cxx - 1.0) * 100.0
            );
        }
    }
}
