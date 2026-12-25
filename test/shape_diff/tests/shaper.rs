//! The shaping sequence and the script shapers against C++, phase by phase and as a whole.
//! The lookups between the phases are the C++ ones; whole runs use the Rust lookups too.
//!
//! `XP_SHAPE_ROUNDS` multiplies the number of random texts and fonts.

mod shaper_support;

use shape_diff::{
    all_fonts, damage, languages, layout_fonts, without_tables, CxxBuffer, CxxPlan, Font, Rng,
    Snapshot, SCRIPTS,
};
use shaper_support::*;
use std::{
    ffi::CString,
    slice,
    sync::atomic::{AtomicUsize, Ordering},
    thread,
};
use xp_shape::{
    buffer::{props, uprops, Buffer, GlyphInfo, RunContext},
    categories::{icat, isyl, ucat, usyl},
    face::Scale,
    list::List,
    lookup_type::{Gsub, LayoutTable, LAYOUT_TABLES},
    plan::{Pause, Plan, Script, ShaperKind},
    shaper::{
        self, indic, language_tags_for, max_run_length, normalize,
        reorder::reorder_for_display,
        tables,
        unicode::{char_data, set_unicode_props, CharData},
        use_shaper,
    },
};

#[repr(C)]
struct Bytes {
    data: *const u8,
    size: usize,
}

extern "C" {
    fn shaper_table(i: usize, out: *mut Bytes) -> bool;
    fn shaper_char_data(cp: u32, out: *mut CharData);
    fn shaper_language_tags(bcp47: *const std::ffi::c_char) -> *const u32;
}

/// Runs `f` for 0..count on a few threads.
fn in_parallel(count: usize, f: impl Fn(usize) + Sync) {
    let next = AtomicUsize::new(0);
    let threads = thread::available_parallelism().map_or(1, |n| n.get().min(6));
    thread::scope(|scope| {
        for _ in 0..threads {
            scope.spawn(|| loop {
                let i = next.fetch_add(1, Ordering::Relaxed);
                if i >= count {
                    return;
                }
                f(i);
            });
        }
    });
}

fn as_bytes<T, const N: usize>(table: &'static [T; N]) -> &'static [u8] {
    // The element types have no padding.
    unsafe { slice::from_raw_parts(table.as_ptr().cast(), size_of_val(table)) }
}

#[test]
fn tables_are_the_same_bytes() {
    let rust = [
        as_bytes(&tables::PROPS),
        as_bytes(&tables::PROPS_INDEX),
        as_bytes(&tables::DECOMPOSITIONS),
        as_bytes(&tables::COMPOSITIONS),
        as_bytes(&tables::LANGUAGES),
        as_bytes(&tables::INDIC_CLASSES),
        as_bytes(&tables::USE_CLASSES),
        as_bytes(&tables::INDIC_TRANSITIONS),
        as_bytes(&tables::USE_TRANSITIONS),
        as_bytes(&tables::INDIC_ACCEPT),
        as_bytes(&tables::USE_ACCEPT),
    ];
    let mut cxx = Bytes {
        data: std::ptr::null(),
        size: 0,
    };
    for (i, rust) in rust.iter().enumerate() {
        assert!(unsafe { shaper_table(i, &mut cxx) });
        let cxx = unsafe { slice::from_raw_parts(cxx.data, cxx.size) };
        assert_eq!(*rust, cxx, "table {i}, Rust then C++");
    }
    assert!(!unsafe { shaper_table(rust.len(), &mut cxx) });
    println!("{} bytes", rust.iter().map(|t| t.len()).sum::<usize>());
}

#[test]
fn character_data_is_the_same() {
    let mut cxx_buffer = CxxBuffer::new();
    let every = (0..0x1_1000).chain((0x1_1000..0x20_0000).step_by(97));
    for cp in every.chain([u32::MAX, u32::MAX - 0x7F, 0x8000_0900]) {
        let mut cxx = char_data(0);
        unsafe { shaper_char_data(cp, &mut cxx) };
        assert_eq!(char_data(cp), cxx, "U+{cp:04X}");

        let mut rust_glyph = GlyphInfo {
            codepoint: cp,
            unicode_props: 0xFFFF,
            ..Default::default()
        };
        let mut cxx_glyph = rust_glyph;
        cxx_buffer.set(&Snapshot::from(&Buffer::new()));
        let mut ignorable = false;
        set_unicode_props(&mut rust_glyph, &mut ignorable);
        unsafe { shaper_set_unicode_props(&mut cxx_glyph, cxx_buffer.as_ptr()) };
        assert_eq!(rust_glyph, cxx_glyph, "U+{cp:04X}");
        assert_eq!(
            ignorable,
            cxx_buffer.snapshot().state.has_default_ignorables
        );
    }
}

#[test]
fn language_tags_are_the_same() {
    fn until_zero(tags: impl Iterator<Item = u32>) -> Vec<u32> {
        tags.take(3).take_while(|&tag| tag != 0).collect()
    }
    let check = |language: &[u8]| {
        let rust = until_zero(language_tags_for(language).iter().copied());
        let text = CString::new(language).unwrap();
        let cxx = unsafe { shaper_language_tags(text.as_ptr()) };
        let mut at = 0;
        // C++ gives one zero or three tags.
        let cxx = until_zero(std::iter::from_fn(|| {
            at += 1;
            Some(unsafe { *cxx.add(at - 1) })
        }));
        assert_eq!(rust, cxx, "{}", String::from_utf8_lossy(language));
        !rust.is_empty()
    };
    let letters = b"abcdefghijklmnopqrstuvwxyzAHIN-_0";
    let mut known = 0;
    check(b"");
    for a in letters {
        check(&[*a]);
        for b in letters {
            for end in [&b""[..], b"-IN", b"_in", b"-", b"  "] {
                known += usize::from(check(&[&[*a, *b], end].concat()));
            }
            for c in letters {
                known += usize::from(check(&[*a, *b, *c]));
                check(&[*a, *b, *c, b'-', b'x']);
                check(&[*a, *b, *c, b'n']);
            }
        }
    }
    assert!(known > 100);
    let rng = Rng::new(20);
    for _ in 0..20_000 {
        let language: Vec<u8> = (0..rng.below(7))
            .map(|_| 1 + rng.below(255) as u8)
            .collect();
        check(&language);
    }
    assert_eq!(language_tags_for(b"hi\0x"), language_tags_for(b"hi"));
}

/// Both shapers' buffers in the same state.
struct Buffers {
    rust: Buffer,
    /// For the run with the Rust lookups.
    joined: Buffer,
    cxx: CxxBuffer,
}

impl Buffers {
    fn new() -> Self {
        Self {
            rust: Buffer::new(),
            joined: Buffer::new(),
            cxx: CxxBuffer::new(),
        }
    }
    /// Starts both from what the Rust buffer holds.
    fn share(&mut self) {
        self.cxx.set(&Snapshot::from(&self.rust));
    }
    #[track_caller]
    fn compare(&self, what: impl std::fmt::Display) {
        Snapshot::from(&self.rust).assert_same(&self.cxx.snapshot(), what);
    }
}

#[test]
fn vowel_constraints_match_for_every_pair() {
    in_parallel(SCRIPTS.len(), |s| {
        let script = SCRIPTS[s];
        let mut both = Buffers::new();
        let mut matched = 0;
        let mut check = |text: &[u32], max_length: usize| {
            assert!(both.rust.prepare(max_length));
            shaper::set_characters(&Plan::new(), text, &mut both.rust, RunContext::default());
            both.share();
            normalize::preprocess_vowel_constraints(script, &mut both.rust);
            unsafe { shaper_vowel_constraints(script as u8, both.cxx.as_ptr()) };
            both.compare(format_args!("{script:?} {text:04X?}"));
            both.rust.len() != text.len()
        };
        for a in 0x08FF..0x0E01 {
            for b in 0x08FF..0x0E01 {
                matched += usize::from(check(&[a, b], 8));
            }
        }
        // Rows of vowels and signs, also with no room for the circles.
        let first = block(script);
        let rng = Rng::new(30 + s as u64);
        for _ in 0..40_000 {
            let text: Vec<u32> = (0..rng.below(12))
                .map(|_| match rng.below(6) {
                    0 => rng.pick(&[0x0930, 0x094D, 0x0907]),
                    1..=3 => first + rng.below(0x15) as u32,
                    _ => first + 0x3A + rng.below(0x1E) as u32,
                })
                .collect();
            check(&text, text.len() + rng.below(4));
        }
        for text in [&[0x0930, 0x094D, 0x0907][..], &[0x0930, 0x094D]] {
            assert_eq!(
                check(text, 8),
                script == Script::Devanagari && text.len() == 3
            );
        }
        assert!(matched > 0, "{script:?}");
    });
}

/// Rows of marks and of letters that compose and decompose, of all scripts at once, in fonts
/// that map any character but some.
#[test]
fn normalization_matches() {
    let font = &layout_fonts()[2].bytes;
    let plain = without_tables(font, &[b"CPac", b"CPpl"]);
    let marks: Vec<u32> = (tables::FIRST..=tables::LAST)
        .filter(|&cp| char_data(cp).ccc != 0)
        .collect();
    let letters: Vec<u32> = tables::DECOMPOSITIONS
        .iter()
        .chain(&tables::COMPOSITIONS)
        .flat_map(|row| row.map(u32::from))
        .chain([0x09AF, 0x0915, 0x25CC])
        .collect();
    in_parallel(24, |i| {
        let rng = Rng::new(300 + i as u64);
        let version = [b'2', b'3'][i % 2];
        let holes = [2, 6, 1_000][i / 2 % 3];
        let cmap = cmap(|cp| (!rng.one_in(holes)).then_some(1 + cp % 200));
        let bytes = with_table(&with_script_version(&plain, version), b"cmap", &cmap);
        let faces = Faces::new(&bytes).unwrap();
        // Without its script the default shaper takes the run.
        let script = [Script::Devanagari, Script::Bengali][i / 6 % 2];
        let subject = Subject::new(&faces, script, &[0; 4]).unwrap();
        let mut both = Buffers::new();
        for run in 0..8_000 * rounds() {
            let mut text = Vec::new();
            for _ in 0..1 + rng.below(4) {
                text.push(rng.pick(&letters));
                let row = rng.pick(&[0, 1, 2, 2, 3, 31, 32, 33]);
                let few: Vec<u32> = (0..3).map(|_| rng.pick(&marks)).collect();
                text.extend((0..row).map(|_| rng.pick(&few)));
                if rng.one_in(2) {
                    text.push(rng.pick(&letters));
                }
            }
            let what = format!("map {i}, run {run}, {:?}", subject.plan.shaper);
            subject.compare_phases(&mut both, &text, RunContext::default(), &what);
        }
    });
}

const PAUSES: [Pause; 9] = [
    Pause::None,
    Pause::IndicSetupSyllables,
    Pause::IndicInitialReordering,
    Pause::IndicFinalReordering,
    Pause::UseSetupSyllables,
    Pause::UseClearSubstitutionFlags,
    Pause::UseRecordRphf,
    Pause::UseRecordPref,
    Pause::UseReorder,
];

fn pauses(shaper: ShaperKind) -> &'static [Pause] {
    match shaper {
        ShaperKind::Default => &PAUSES[..1],
        ShaperKind::Indic => &PAUSES[1..4],
        ShaperKind::Use => &PAUSES[4..],
    }
}

/// One font, script and language, ready to shape with both.
struct Subject<'a> {
    faces: &'a Faces<'a>,
    plan: Plan,
    cxx_plan: CxxPlan,
    lookups: CxxLookups<'a>,
    scale: Scale,
}

impl<'a> Subject<'a> {
    fn new(faces: &'a Faces<'a>, script: Script, language: &[u32; 4]) -> Option<Self> {
        let (plan, cxx_plan) = faces.plans(script, language)?;
        Some(Self {
            faces,
            plan,
            cxx_plan,
            lookups: CxxLookups::new(&faces.cxx),
            scale: Scale::new(2133, 33, faces.rust.upem()),
        })
    }

    fn run_pause(&self, both: &mut Buffers, pause: Pause) {
        shaper::run_pause(
            pause,
            &self.lookups,
            &self.faces.rust,
            &self.plan,
            &mut both.rust,
        );
        let (face, plan) = (self.faces.cxx.as_ptr(), self.cxx_plan.as_ptr());
        unsafe { shaper_run_pause(pause as u8, face, plan, both.cxx.as_ptr()) };
    }

    /// Compares the buffers after each phase up to the end of GSUB.
    fn compare_phases(&self, both: &mut Buffers, text: &[u32], context: RunContext, what: &str) {
        let at = |phase: &str| format!("{what} {text:04X?} {context:?}: {phase}");
        let (face, plan) = (&self.faces.rust, &self.plan);
        let (cxx_face, cxx_plan) = (self.faces.cxx.as_ptr(), self.cxx_plan.as_ptr());
        assert!(both.rust.prepare(text.len() * 2 + 16));
        both.rust.partial_context = context.partial;
        both.rust.max_ops = (text.len() as i32 * 64).max(1024);
        // `character_data_is_the_same` and `compare_run` check this phase.
        shaper::set_characters(plan, text, &mut both.rust, context);
        both.share();

        if plan.shaper != ShaperKind::Default {
            normalize::preprocess_vowel_constraints(plan.script, &mut both.rust);
            unsafe { shaper_vowel_constraints(plan.script as u8, both.cxx.as_ptr()) };
            both.compare(at("vowel constraints"));
        }
        normalize::normalize(face, plan, &mut both.rust);
        unsafe { shaper_normalize(cxx_face, cxx_plan, both.cxx.as_ptr()) };
        both.compare(at("normalization"));
        if !both.rust.successful {
            return;
        }
        match plan.shaper {
            ShaperKind::Default => {}
            ShaperKind::Indic => indic::setup_masks(&mut both.rust),
            ShaperKind::Use => use_shaper::setup_masks(&mut both.rust),
        }
        unsafe { shaper_setup_masks(plan.shaper as u8, both.cxx.as_ptr()) };
        both.compare(at("categories"));
        shaper::map_glyphs(face, plan, &mut both.rust);
        both.share();

        let mut first = 0;
        for stage in plan.stages[Gsub].iter() {
            let last = usize::from(stage.last_lookup);
            for i in first..last {
                let settings = plan.settings(face, Gsub, i);
                if settings
                    .digest
                    .is_some_and(|digest| !digest.may_intersect(&both.rust.digest))
                {
                    continue;
                }
                let index = plan.lookups[Gsub][i].index;
                self.lookups
                    .apply_to(&self.scale, &mut both.cxx, Gsub, index, &settings);
                restore(&mut both.rust, &both.cxx.snapshot());
                if !both.rust.successful {
                    return;
                }
            }
            first = last;
            if stage.pause == Pause::None {
                continue;
            }
            self.run_pause(both, stage.pause);
            both.compare(at(&format!("{:?}", stage.pause)));
            if !both.rust.successful {
                return;
            }
            both.rust.refresh_digest();
            both.share();
        }
    }

    /// Compares the buffers after the whole run; returns whether it was shaped.
    fn compare_run(
        &self,
        both: &mut Buffers,
        text: &[u32],
        context: RunContext,
        what: &str,
    ) -> bool {
        let rust = shaper::shape_with(
            &self.lookups,
            &self.faces.rust,
            &self.scale,
            &self.plan,
            text,
            &mut both.rust,
            context,
        );
        let cxx = cxx_shape(
            &self.faces.cxx,
            &self.scale,
            &self.cxx_plan,
            text,
            &mut both.cxx,
            context,
        );
        assert_eq!(rust, cxx, "{what} {text:04X?} {context:?}: Rust then C++");
        both.compare(format_args!("{what} {text:04X?} {context:?}: whole run"));
        assert_eq!(max_run_length(&both.rust), unsafe {
            shaper_max_run_length(both.cxx.as_ptr()) as usize
        });
        let joined = shaper::shape(
            &self.faces.rust,
            &self.scale,
            &self.plan,
            text,
            &mut both.joined,
            context,
        );
        let what = format_args!("{what} {text:04X?} {context:?}: Rust lookups");
        assert_eq!(joined, cxx, "{what}");
        Snapshot::from(&both.joined).assert_same(&both.cxx.snapshot(), what);
        rust
    }

    fn compare(&self, both: &mut Buffers, text: &[u32], context: RunContext, what: &str) -> bool {
        self.compare_phases(both, text, context, what);
        self.compare_run(both, text, context, what)
    }
}

/// The font as it is, and changed so that each shaper and each special case gets used.
fn variants(font: &Font, rng: &Rng) -> Vec<(&'static str, Vec<u8>)> {
    let built = without_tables(&font.bytes, &[b"CPac", b"CPpl"]);
    let mut out = vec![
        ("version 3 tags", with_script_version(&built, b'3')),
        ("old tags", with_script_version(&built, b'0')),
        ("no GDEF", without_tables(&built, &[b"GDEF"])),
        ("no GPOS", without_tables(&built, &[b"GPOS"])),
        ("no layout", without_tables(&built, &[b"GSUB", b"GPOS"])),
    ];
    if let Some(faces) = Faces::new(&built) {
        for rate in [3, 20] {
            let cmap = cmap_with_holes(&faces.rust, rng, rate);
            out.push(("holes in cmap", with_table(&built, b"cmap", &cmap)));
            let version3 = with_script_version(&built, b'3');
            out.push(("holes, version 3", with_table(&version3, b"cmap", &cmap)));
        }
    }
    out.push(("built plans", built));
    out.push(("as it is", font.bytes.clone()));
    out
}

#[test]
fn texts_match_in_all_scripts_and_fonts() {
    let fonts = all_fonts();
    let letters = letters();
    let syllables: Vec<_> = letters.iter().map(Letters::syllables).collect();
    let counts = [const { AtomicUsize::new(0) }; 5]; // texts, refused, and per shaper
    in_parallel(fonts.len(), |f| {
        let font = &fonts[f];
        let rng = Rng::new(100 + f as u64);
        let mut both = Buffers::new();
        for (variant, bytes) in variants(font, &rng) {
            let Some(faces) = Faces::new(&bytes) else {
                continue;
            };
            for (s, script) in SCRIPTS.into_iter().enumerate() {
                let Some(subject) = Subject::new(&faces, script, &[0; 4]) else {
                    continue;
                };
                let what = format!("{} ({variant}), {script:?}", font.name);
                let mut check = |text: &[u32]| {
                    let context = random_context(&rng, text.len());
                    let shaped = subject.compare(&mut both, text, context, &what);
                    counts[0].fetch_add(1, Ordering::Relaxed);
                    counts[1].fetch_add(usize::from(!shaped), Ordering::Relaxed);
                    counts[2 + subject.plan.shaper as usize].fetch_add(1, Ordering::Relaxed);
                };
                // A font without the script draws missing glyphs only.
                let share = if faces.draws(script) { 1 } else { 40 };
                let some = 6 * share / rounds().min(6 * share);
                for text in &syllables[s] {
                    if rng.one_in(some.max(1)) {
                        check(text);
                    }
                }
                for _ in 0..1_500 * rounds() / share {
                    check(&letters[s].random(&rng));
                }
            }
        }
    });
    let counts = counts.map(AtomicUsize::into_inner);
    println!("texts, refused, default, Indic, USE: {counts:?}");
    assert!(counts[2..].iter().all(|&count| count > 0), "{counts:?}");
}

/// The project has fonts with lookups for two scripts only, and none with the feature `pref`.
#[test]
fn texts_match_with_lookups_for_every_script() {
    let fonts = layout_fonts();
    let letters = letters();
    in_parallel(fonts.len() * SCRIPTS.len() * 6, |i| {
        let font = &fonts[i % fonts.len()];
        let s = i / fonts.len() % SCRIPTS.len();
        let kind = i / fonts.len() / SCRIPTS.len();
        if !font.name.contains("Devanagari") {
            return;
        }
        let rng = Rng::new(5_000 + i as u64);
        let built = without_tables(&font.bytes, &[b"CPac", b"CPpl"]);
        let bytes = as_script(&built, SCRIPTS[s], kind % 2 == 1);
        let bytes = with_script_version(&bytes, [b'2', b'3', b'0'][kind / 2]);
        let faces = Faces::new(&bytes).unwrap();
        let subject = Subject::new(&faces, SCRIPTS[s], &[0; 4]).unwrap();
        assert!(
            !subject.plan.lookups[Gsub].is_empty(),
            "{:?}, kind {kind}",
            SCRIPTS[s]
        );
        let mut both = Buffers::new();
        let what = format!("{} as {:?}, kind {kind}", font.name, SCRIPTS[s]);
        for _ in 0..1_500 * rounds() {
            let text = letters[s].random(&rng);
            let context = random_context(&rng, text.len());
            subject.compare(&mut both, &text, context, &what);
        }
    });
}

#[test]
fn texts_match_in_every_language() {
    let fonts = layout_fonts();
    let letters = letters();
    let languages = languages();
    in_parallel(fonts.len() * languages.len(), |i| {
        let (font, language) = (&fonts[i % fonts.len()], &languages[i / fonts.len()]);
        let rng = Rng::new(1_000 + i as u64);
        let faces = Faces::new(&font.bytes).unwrap();
        let mut both = Buffers::new();
        for (s, script) in SCRIPTS.into_iter().enumerate() {
            let subject = Subject::new(&faces, script, language).unwrap();
            let what = format!("{}, {script:?}, {language:08X?}", font.name);
            for _ in 0..40 * rounds() {
                let text = letters[s].random(&rng);
                subject.compare(&mut both, &text, RunContext::default(), &what);
            }
        }
    });
}

#[test]
fn damaged_fonts_match() {
    let fonts = layout_fonts();
    let letters = letters();
    let (refused, unusable) = (AtomicUsize::new(0), AtomicUsize::new(0));
    in_parallel(3_000 * rounds(), |i| {
        let rng = Rng::new(10_000 + i as u64);
        let mut bytes = fonts[i % fonts.len()].bytes.clone();
        if rng.one_in(3) {
            bytes = with_script_version(&bytes, b'3');
        }
        if rng.one_in(2) {
            bytes = without_tables(&bytes, &[b"CPac", b"CPpl"]);
        }
        let tags: &[&[u8; 4]] = rng.pick(&[
            &[b"cmap"][..],
            &[b"GSUB", b"GPOS"],
            &[b"GDEF", b"hmtx", b"hhea", b"maxp", b"head"],
            &[b"CPpl", b"CPac"],
        ]);
        damage(&mut bytes, &rng, tags);
        let Some(faces) = Faces::new(&bytes) else {
            unusable.fetch_add(1, Ordering::Relaxed);
            return;
        };
        let mut both = Buffers::new();
        for (s, script) in SCRIPTS.into_iter().enumerate() {
            if !faces.draws(script) && !rng.one_in(8) {
                continue;
            }
            let Some(subject) = Subject::new(&faces, script, &[0; 4]) else {
                continue;
            };
            for _ in 0..40 {
                let text = letters[s].random(&rng);
                let context = random_context(&rng, text.len());
                let what = format!("damaged font {i}, {script:?}");
                if !subject.compare(&mut both, &text, context, &what) {
                    refused.fetch_add(1, Ordering::Relaxed);
                }
            }
        }
    });
    println!("{refused:?} texts refused, {unusable:?} fonts not usable");
}

/// Glyph strings that no font would make: any category, position, syllable and flags.
#[test]
fn made_up_glyph_strings_match_after_each_pause() {
    let fonts = layout_fonts();
    let indic = [
        icat::X,
        icat::C,
        icat::C,
        icat::V,
        icat::N,
        icat::H,
        icat::H,
        icat::ZWNJ,
        icat::ZWJ,
        icat::M,
        icat::SM,
        icat::A,
        icat::PLACEHOLDER,
        icat::DOTTEDCIRCLE,
        icat::RS,
        icat::MPst,
        icat::Repha,
        icat::Ra,
        icat::Ra,
        icat::CM,
        icat::Symbol,
        icat::CS,
        icat::SMPst,
    ];
    in_parallel(fonts.len() * SCRIPTS.len() * 3, |i| {
        let rng = Rng::new(50_000 + i as u64);
        let version = [b'2', b'3', b'0'][i / fonts.len() / SCRIPTS.len()];
        let plain = without_tables(&fonts[i % fonts.len()].bytes, &[b"CPac", b"CPpl"]);
        let script = SCRIPTS[i / fonts.len() % SCRIPTS.len()];
        let plain = if fonts[i % fonts.len()].name.contains("Devanagari") {
            as_script(&plain, script, rng.one_in(2))
        } else {
            plain
        };
        let bytes = with_script_version(&plain, version);
        let faces = Faces::new(&bytes).unwrap();
        let subject = Subject::new(&faces, script, &[0; 4]).unwrap();
        let plan = &subject.plan;
        let masks = &plan.indic_masks;
        let bits = [
            masks.pref,
            masks.half,
            masks.rphf,
            plan.use_rphf_mask,
            1,
            plan.global_mask,
        ];
        let virama = plan
            .indic_config
            .and_then(|config| faces.rust.nominal_glyph(config.virama));
        let mut both = Buffers::new();
        for run in 0..4_000 * rounds() {
            let length = rng.below(14);
            assert!(both.rust.prepare(length + rng.below(5)));
            both.rust.partial_context = rng.one_in(4);
            both.rust.has_broken_syllable = !rng.one_in(4);
            let mut syllable = 0x10;
            let calm = rng.one_in(2);
            for _ in 0..length {
                if rng.one_in(5) {
                    let kind = match plan.shaper {
                        ShaperKind::Use => rng.below(usize::from(usyl::NON_CLUSTER) + 1),
                        _ => rng.below(usize::from(isyl::NON_INDIC) + 1),
                    };
                    syllable = GlyphInfo::pack_syllable(1 + rng.below(3) as u32, kind as u8);
                }
                let random = rng.next();
                let flags = props::SUBSTITUTED | props::LIGATED | props::MULTIPLIED;
                both.rust.info.push(GlyphInfo {
                    codepoint: match virama {
                        Some(virama) if rng.one_in(4) => virama,
                        _ => rng.below(faces.rust.glyph_count() as usize) as u32,
                    },
                    mask: rng.pick(&bits) | rng.pick(&bits),
                    glyph_index: random as u16,
                    glyph_props: if calm {
                        0
                    } else {
                        (random >> 16) as u16 & flags
                    },
                    unicode_props: rng.pick(&[(random >> 32) as u16, 7, 12 | uprops::CONTINUATION]),
                    lig_props: rng.pick(&[0, 0, (random >> 48) as u8]),
                    syllable,
                    category: match plan.shaper {
                        ShaperKind::Use if rng.one_in(4) => rng.pick(&[
                            ucat::R,
                            ucat::VPre,
                            ucat::H,
                            ucat::ZWNJ,
                            ucat::CGJ,
                            ucat::B,
                            ucat::VMPre,
                        ]),
                        ShaperKind::Use => rng.below(57) as u8,
                        _ => rng.pick(&indic),
                    },
                    position: rng.below(15) as u8,
                });
            }
            both.share();
            let start = Snapshot::from(&both.rust);
            for &pause in pauses(plan.shaper) {
                restore(&mut both.rust, &start);
                both.cxx.set(&start);
                subject.run_pause(&mut both, pause);
                both.compare(format_args!("{script:?} run {run} {pause:?} {start:?}"));
            }
        }
    });
}

#[test]
fn long_runs_match() {
    let fonts = layout_fonts();
    for (font, script) in [(2, Script::Devanagari), (3, Script::Sinhala)] {
        let faces = Faces::new(&fonts[font].bytes).unwrap();
        let subject = Subject::new(&faces, script, &[0; 4]).unwrap();
        let mut both = Buffers::new();
        let ka = if script == Script::Sinhala {
            0x0D9A
        } else {
            0x0915
        };
        // Positions are 16-bit: a run of more than 32,760 characters is refused.
        for (length, fits) in [(0, true), (32_760, true), (32_761, false), (70_000, false)] {
            let text = vec![ka; length];
            let shaped = subject.compare_run(&mut both, &text, RunContext::default(), "long");
            assert_eq!(shaped, fits, "{length}");
            assert!(shaped || both.rust.successful);
        }
        // Growth: each of these becomes three characters, or gets a dotted circle.
        for (cp, limit) in [(0x0DDD, 16), (0x0D4A, 100), (0x093F, 100)] {
            for length in 1..60 {
                let text = vec![cp; length];
                let shaped = subject.compare(&mut both, &text, RunContext::default(), "growth");
                if length > limit && script == Script::Sinhala {
                    assert!(!shaped, "{length}");
                }
            }
        }
    }
}

#[test]
fn display_reordering_matches() {
    let letters = letters();
    let check = |text: &[u8]| {
        let mut out = List::new();
        let rust = reorder_for_display(text, &mut out).then(|| out.to_vec());
        assert_eq!(rust, cxx_reorder(text), "{text:X?}: Rust then C++");
        rust.is_some()
    };
    let encode =
        |text: &[u32]| -> String { text.iter().filter_map(|&cp| char::from_u32(cp)).collect() };
    in_parallel(letters.len(), |s| {
        let rng = Rng::new(70_000 + s as u64);
        let mut changed = 0;
        for text in letters[s].syllables() {
            changed += usize::from(check(encode(&text).as_bytes()));
        }
        for _ in 0..60_000 * rounds() {
            let mut text = encode(&letters[s].random(&rng)).into_bytes();
            // Damaged UTF-8, and a text that ends early.
            for _ in 0..rng.pick(&[0, 0, 1, 4]) {
                let at = rng.below(text.len());
                let bytes = [0xE0, 0xA4, 0x80, 0xBF, 0xF0, 0xC2, 0xED, 0xFF, 0x41, 0xE2];
                match rng.below(8) {
                    0 => text[at] = 0,
                    1 => text.truncate(at + 1),
                    2 => text[at] = rng.next() as u8,
                    3 => text.insert(at, rng.pick(&bytes)),
                    _ => text[at] = rng.pick(&bytes),
                }
            }
            // The C++ text ends at a NUL.
            let end = text.iter().position(|&b| b == 0).unwrap_or(text.len());
            changed += usize::from(check(&text[..end]));
            let (mut whole, mut cut) = (List::new(), List::new());
            assert_eq!(
                reorder_for_display(&text, &mut whole),
                reorder_for_display(&text[..end], &mut cut)
            );
            assert_eq!(whole[..], cut[..]);
        }
        assert!(changed > 0, "script {s}");
    });
    // Every character alone, after a consonant and after a virama.
    for cp in (0x80..0x3000).chain(0xD000..0xD800).chain(0xFFF0..0x1_0100) {
        for before in [&[][..], &[0x0915], &[0x0915, 0x094D], &[0x0DBB, 0x0DCA]] {
            check(encode(&[before, &[cp, 0x0915, 0x093F]].concat()).as_bytes());
        }
    }
}

#[test]
fn both_tables_are_planned() {
    // The texts above mean little unless plans have stages and lookups.
    let fonts = layout_fonts();
    let faces = Faces::new(&fonts[2].bytes).unwrap();
    let subject = Subject::new(&faces, Script::Devanagari, &[0; 4]).unwrap();
    let count = |table: LayoutTable| subject.plan.lookups[table].len();
    assert!(LAYOUT_TABLES.into_iter().all(|table| count(table) > 3));
}
