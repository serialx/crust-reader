//! Plans against C++, field by field: all fonts, scripts and languages, damaged fonts, and
//! made-up GSUB and GPOS tables.

use shape_diff::{
    all_fonts, assert_same_plan, damage, head_and_maxp, languages, layout_fonts, pack,
    random_layout, sfnt, table_range, without_tables, CxxFace, CxxFaceData, CxxPlan, Field,
    RawTable, Rng, SCRIPTS,
};
use std::mem::{offset_of, size_of};
use xp_shape::{
    categories::INDIC_CONFIGS,
    face::{Face, FaceTables},
    lookup_type::{Gpos, Gsub, LAYOUT_TABLES},
    plan::{select_language_system, Plan, PlannedLookup, Script, ShaperKind, Stage},
};

extern "C" {
    fn ot_select_language_system(
        face: *const CxxFaceData,
        table: i32,
        script: u8,
        languages: *const u32,
        chosen: *mut u32,
        key: *mut u32,
        lang_sys: *mut RawTable,
    );
    fn ot_indic_configs(out: *mut u32) -> usize;
}

fn compare_language_system(
    face: &Face,
    cxx: &CxxFace,
    script: Script,
    languages: &[u32; 4],
    what: &str,
) {
    for t in LAYOUT_TABLES {
        let rust = select_language_system(face.layout(t), script, languages);
        let (mut chosen, mut key, mut lang_sys) = (0, 0, RawTable::NONE);
        unsafe {
            ot_select_language_system(
                cxx.as_ptr(),
                t as i32,
                script as u8,
                languages.as_ptr(),
                &mut chosen,
                &mut key,
                &mut lang_sys,
            )
        }
        assert_eq!((rust.chosen_script, rust.key), (chosen, key), "{what}");
        assert!(lang_sys.is(rust.lang_sys), "{what}: {t:?} {script:?}");
    }
}

/// How often each outcome was seen, so that a test cannot pass on empty plans alone.
#[derive(Default, Debug)]
struct Seen {
    built: [usize; 3],
    loaded: usize,
    refused: usize,
    lookups: usize,
}

/// Builds and loads a plan with both shapers and compares them.
fn compare_plans(
    face: &Face,
    cxx: &CxxFace,
    script: Script,
    languages: &[u32; 4],
    what: &str,
    seen: &mut Seen,
) {
    compare_language_system(face, cxx, script, languages, what);
    for load in [false, true] {
        let what = &format!("{what}, {script:?}, {languages:x?}, load {load}");
        let (mut rust, mut c) = (Plan::new(), CxxPlan::new());
        let (made, cxx_made) = if load {
            (
                rust.load(face, script, languages),
                c.load(cxx, script, languages),
            )
        } else {
            (
                rust.build(face, script, languages),
                c.build(cxx, script, languages),
            )
        };
        assert_eq!(made, cxx_made, "{what}");
        assert_same_plan(&rust, face, &c, what);
        assert_eq!(
            rust.memory_bytes() - size_of::<Plan>(),
            c.heap_bytes(),
            "{what}: heap"
        );
        match (made, load) {
            (false, false) => seen.refused += 1,
            (false, true) => {}
            (true, true) => seen.loaded += 1,
            (true, false) => seen.built[rust.shaper as usize] += 1,
        }
        seen.lookups += rust.lookups[Gsub].len() + rust.lookups[Gpos].len();
    }
}

fn faces<'a>(font: &'a [u8], what: &str) -> Option<(Face<'a>, CxxFace<'a>)> {
    let rust = FaceTables::from_sfnt(font).and_then(|tables| Face::new(&tables));
    let cxx = CxxFace::new(font);
    assert_eq!(rust.is_some(), cxx.is_some(), "{what}");
    rust.zip(cxx)
}

#[test]
fn plan_types_and_settings_match() {
    // `assert_same_plan` reads C++ arrays of these as Rust ones.
    assert_eq!((size_of::<PlannedLookup>(), size_of::<Stage>()), (8, 4));
    assert_eq!(offset_of!(PlannedLookup, flags), 2);
    assert_eq!(offset_of!(PlannedLookup, mask), 4);
    assert_eq!(offset_of!(Stage, pause), 2);
    let mut cxx = [0; 64];
    let count = unsafe { ot_indic_configs(cxx.as_mut_ptr()) };
    let rust: Vec<u32> = INDIC_CONFIGS
        .iter()
        .flat_map(|c| {
            [
                c.virama,
                c.reph_pos.into(),
                c.reph_mode as u32,
                c.blwf_mode as u32,
            ]
        })
        .collect();
    assert_eq!(rust, cxx[..count]);
}

/// Every project font, script and language; with and without the converter's own tables.
#[test]
fn all_fonts_scripts_and_languages_match() {
    let languages = languages();
    let fonts = all_fonts();
    let next = std::sync::atomic::AtomicUsize::new(0);
    let threads = std::thread::available_parallelism().map_or(2, |n| n.get().min(6));
    let seen = std::sync::Mutex::new(Seen::default());
    std::thread::scope(|scope| {
        for _ in 0..threads {
            scope.spawn(|| {
                while let Some(font) =
                    fonts.get(next.fetch_add(1, std::sync::atomic::Ordering::Relaxed))
                {
                    let mut own = Seen::default();
                    for hidden in [&[][..], &[b"CPac"], &[b"CPac", b"CPpl"], &[b"GDEF"]] {
                        // Other fonts have none of the converter's tables to hide.
                        if hidden.contains(&b"CPac") && table_range(&font.bytes, b"CPac").is_none()
                        {
                            continue;
                        }
                        let bytes = without_tables(&font.bytes, hidden);
                        let what = &format!("{} without {}", font.name, hidden.len());
                        let (face, cxx) = faces(&bytes, what).expect(what);
                        for script in SCRIPTS {
                            for language in &languages {
                                compare_plans(&face, &cxx, script, language, what, &mut own);
                            }
                        }
                    }
                    let mut all = seen.lock().unwrap();
                    for (all, own) in all.built.iter_mut().zip(own.built) {
                        *all += own;
                    }
                    all.loaded += own.loaded;
                    all.lookups += own.lookups;
                }
            });
        }
    });
    let seen = seen.into_inner().unwrap();
    println!("{} fonts, {seen:?}", fonts.len());
    assert!(seen.built.iter().all(|&n| n > 100) && seen.loaded > 100);
}

#[test]
fn damaged_fonts_match() {
    let rng = Rng::new(31);
    let fonts = layout_fonts();
    let mut seen = Seen::default();
    for run in 0..6_000 {
        let source = &fonts[run % fonts.len()];
        let mut font = source.bytes.clone();
        // CPpl first: a plan is loaded when the font has one.
        let tables: &[&[u8; 4]] = if run % 2 == 0 {
            &[b"CPpl"]
        } else {
            &[b"GSUB", b"GPOS", b"CPac", b"GDEF"]
        };
        damage(&mut font, &rng, tables);
        let what = &format!("run {run}, {}", source.name);
        let Some((face, cxx)) = faces(&font, what) else {
            continue;
        };
        let own = [
            Script::Devanagari,
            Script::Bengali,
            Script::Devanagari,
            Script::Sinhala,
            Script::Tamil,
        ][run % 5];
        let marathi = [u32::from_be_bytes(*b"MAR "), 0, 0, 0];
        for script in [own, rng.pick(&SCRIPTS)] {
            compare_plans(&face, &cxx, script, &[0; 4], what, &mut seen);
            compare_plans(&face, &cxx, script, &marathi, what, &mut seen);
        }
    }
    println!("{seen:?}");
    assert!(seen.loaded > 1_000 && seen.loaded < 24_000, "{seen:?}");
}

/// Damages the plan stored in the fonts, wherever the converter's records point.
#[test]
fn damaged_compiled_plans_match() {
    let rng = Rng::new(32);
    let mut seen = Seen::default();
    for run in 0..20_000 {
        let fonts = &layout_fonts_once()[run % 5];
        let (start, length) = table_range(&fonts.bytes, b"CPpl").unwrap();
        let count = u16::from_be_bytes([fonts.bytes[start + 2], fonts.bytes[start + 3]]);
        let record = start + 4 + 14 * rng.below(count.into());
        let offset = u32::from_be_bytes(fonts.bytes[record + 10..record + 14].try_into().unwrap());
        let body = start + offset as usize;
        let script = SCRIPTS[usize::from(fonts.bytes[record])];
        // One byte of the header, the masks, the stages or the lookups. Restored below.
        let reach = (start + length - body).min(rng.pick(&[12, 64, 160, 2_000]));
        let at = body + rng.below(reach);
        let mut font = fonts.bytes.clone();
        font[at] = rng.pick(&[0, 1, 2, 3, 4, 5, 8, 9, 0xFF, rng.next() as u8]);
        let what = &format!("run {run}, {} byte {at}", fonts.name);
        let (face, cxx) = faces(&font, what).unwrap();
        let mut keys = [0; 4];
        keys[0] = u32::from_be_bytes(font[record + 2..record + 6].try_into().unwrap());
        compare_plans(&face, &cxx, script, &keys, what, &mut seen);
    }
    println!("{seen:?}");
    assert!((5_000..19_500).contains(&seen.loaded), "{seen:?}");
}

fn layout_fonts_once() -> &'static [shape_diff::Font] {
    static FONTS: std::sync::OnceLock<Vec<shape_diff::Font>> = std::sync::OnceLock::new();
    FONTS.get_or_init(layout_fonts)
}

/// A CPpl table with a small plan for each script, some of them wrong.
fn random_compiled_plans(rng: &Rng) -> Vec<u8> {
    let count = 1 + rng.below(3);
    let mut fields = vec![Field::U16(1), Field::U16((SCRIPTS.len() * count) as u16)];
    let mut bodies = Vec::new();
    for script in SCRIPTS {
        for _ in 0..count {
            let key = |rng: &Rng| rng.pick(&[0, 0, 0, u32::from_be_bytes(*b"dflt")]);
            fields.extend([Field::U16((script as u16) << 8), Field::U32(key(rng))]);
            fields.extend([Field::U32(key(rng)), Field::Offset32(bodies.len())]);
            let chosen = rng.pick(&[b"dev2", b"deva", b"dev3", b"DFLT"]);
            let shaper = rng.pick(&[0, 1, 1, 1, 2, 2, 3, 0xFF]);
            let stages = [rng.below(6), rng.below(3)];
            let mut body = vec![
                Field::U32(u32::from_be_bytes(*chosen)),
                Field::U16(shaper << 8),
                Field::U16(0),
                Field::U32(1 << 31),
            ];
            body.extend((0..10).map(|i| Field::U32(rng.pick(&[0, 1 << 31, 1 << i]))));
            body.extend((0..4).map(|_| {
                let stage = || rng.pick(&[0xFF, rng.below(stages[0] + 2) as u16]);
                Field::U16(stage() << 8 | stage())
            }));
            for (table, stages) in stages.into_iter().enumerate() {
                let lookups = rng.below(5) as u16;
                body.extend([Field::U16(stages as u16), Field::U16(lookups)]);
                let mut last = 0;
                for stage in 0..stages {
                    last = if stage + 1 == stages {
                        lookups
                    } else {
                        last + rng.below(usize::from(lookups - last) + 1) as u16
                    };
                    let own = match shaper {
                        1 => 1 + rng.below(3) as u16,
                        2 => 4 + rng.below(5) as u16,
                        _ => 0,
                    };
                    let any = rng.below(10) as u16;
                    let pause = if rng.one_in(12) {
                        any
                    } else {
                        own * (1 - table as u16)
                    };
                    body.extend([Field::U16(last), Field::U16(pause << 8)]);
                }
                for _ in 0..lookups {
                    let index = rng.below(3) as u16;
                    body.extend([Field::U16(index), Field::U16(rng.next() as u16)]);
                    body.push(Field::U32(rng.next() as u32));
                }
            }
            bodies.push(pack(&body, &[]));
        }
    }
    pack(&fields, &bodies)
}

/// Made-up tables reach what the fonts do not have: feature variations, required features,
/// repeated features and lookups, too many lookups, lists that are not sorted.
#[test]
fn random_layout_tables_match() {
    let rng = Rng::new(33);
    let languages = languages();
    let mut seen = Seen::default();
    for run in 0..60_000 {
        let [head, maxp] = head_and_maxp(1000, 500);
        let mut tables = vec![head, maxp, (b"cmap", vec![0; 4])];
        for tag in [b"GSUB", b"GPOS"] {
            if !rng.one_in(10) {
                tables.push((tag, random_layout(&rng)));
            }
        }
        tables.push((b"CPpl", random_compiled_plans(&rng)));
        let mut font = sfnt(&tables);
        if rng.one_in(3) {
            damage(&mut font, &rng, &[b"GSUB", b"GPOS"]);
        }
        let what = &format!("run {run}");
        let (face, cxx) = faces(&font, what).expect(what);
        let script = rng.pick(&[
            Script::Devanagari,
            Script::Bengali,
            Script::Telugu,
            Script::Kannada,
            Script::Malayalam,
            Script::Sinhala,
        ]);
        let mut language = rng.pick(&languages);
        if rng.one_in(4) {
            // Three tags, as no table entry has today.
            language[0] = u32::from_be_bytes(*b"HIN ");
            language[1] = u32::from_be_bytes(*b"BEN ");
            language[2] = u32::from_be_bytes(*b"MAR ");
        }
        compare_plans(&face, &cxx, script, &language, what, &mut seen);
    }
    println!("{seen:?}");
    assert!(seen.built.iter().all(|&n| n > 5_000), "{seen:?}");
    assert!(seen.refused > 10 && seen.loaded > 2_000, "{seen:?}");
}

/// A plan that is used again gives the same as C++, whatever it held before.
#[test]
fn a_plan_can_be_reused() {
    let fonts = layout_fonts();
    let (mut rust, mut cxx) = (Plan::new(), CxxPlan::new());
    let rng = Rng::new(34);
    for run in 0..400 {
        let font = &fonts[rng.below(fonts.len())];
        let (face, cxx_face) = faces(&font.bytes, &font.name).unwrap();
        let script = rng.pick(&SCRIPTS);
        let (made, cxx_made) = if rng.one_in(2) {
            (
                rust.load(&face, script, &[0]),
                cxx.load(&cxx_face, script, &[0; 4]),
            )
        } else {
            (
                rust.build(&face, script, &[]),
                cxx.build(&cxx_face, script, &[0; 4]),
            )
        };
        assert_eq!(made, cxx_made);
        assert_same_plan(&rust, &face, &cxx, format!("run {run}"));
    }
    assert_eq!(Plan::new().shaper, ShaperKind::Default);
}
