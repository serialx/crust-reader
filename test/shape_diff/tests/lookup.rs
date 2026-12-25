//! Applying lookups, against C++: the whole buffer after each lookup.

mod random_font;

use random_font::{long_rule_font, random_font};
use shape_diff::{
    all_fonts, damage, layout_fonts, CxxBuffer, CxxBufferData, CxxFace, CxxFaceData, Font, Rng,
    Snapshot,
};
use std::{
    collections::{BTreeMap, HashSet},
    env,
    ffi::c_void,
    fs,
    ptr::{null, NonNull},
    slice, thread,
};
use xp_shape::{
    buffer::{Buffer, GlyphInfo, GlyphPosition},
    digest::Digest,
    face::{subtable, subtable_count, Face, FaceTables, Scale},
    lookup::{apply_lookup, propagate_attachment_offsets, would_substitute},
    lookup_type::{resolve_extension, Gpos, Gsub, LayoutTable, LAYOUT_TABLES},
    plan::{
        filters::{append_subtable_digests, lookup_digest, LookupSettings},
        Plan, Script, WouldFeature,
    },
    table::Table,
};

#[repr(C)]
struct RawSettings {
    digest: Digest,
    subtable_digests: *const u8,
    mask: u32,
    has_digest: bool,
    auto_zwnj: bool,
    auto_zwj: bool,
    random: bool,
    per_syllable: bool,
}

#[repr(C)]
struct CxxPlanData {
    _opaque: [u8; 0],
}
type Hook = extern "C" fn(*mut c_void, *mut CxxBufferData, i32, u32, *const RawSettings);

extern "C" {
    fn ot_lookup_apply(
        face: *const CxxFaceData,
        scale: *const Scale,
        buffer: *mut CxxBufferData,
        table: i32,
        lookup: u32,
        settings: *const RawSettings,
    );
    fn ot_lookup_propagate(buffer: *mut CxxBufferData);
    fn ot_lookup_would(
        face: *const CxxFaceData,
        lookup: u32,
        digest: *const Digest,
        glyphs: *const u32,
        count: u32,
        zero_context: bool,
    ) -> bool;
    fn ot_lookup_plan_new(
        face: *const CxxFaceData,
        script: u8,
        languages: *const u32,
    ) -> *mut CxxPlanData;
    fn ot_lookup_plan_free(plan: *mut CxxPlanData);
    fn ot_lookup_plan_would(
        plan: *const CxxPlanData,
        face: *const CxxFaceData,
        feature: u8,
        glyphs: *const u32,
        count: u32,
    ) -> bool;
    fn ot_lookup_shape(
        face: *const CxxFaceData,
        scale: *const Scale,
        plan: *const CxxPlanData,
        text: *const u32,
        count: u32,
        buffer: *mut CxxBufferData,
        hook: Hook,
        context: *mut c_void,
    ) -> bool;
}

const SCRIPTS: [Script; 10] = [
    Script::Devanagari,
    Script::Bengali,
    Script::Gurmukhi,
    Script::Gujarati,
    Script::Oriya,
    Script::Tamil,
    Script::Telugu,
    Script::Kannada,
    Script::Malayalam,
    Script::Sinhala,
];

fn random(seed: u64) -> Rng {
    Rng(seed)
}

/// How often each case came up, so a test can tell that it is not empty.
#[derive(Default, Debug)]
struct Seen(BTreeMap<String, u64>);

impl Seen {
    fn add(&mut self, what: impl Into<String>) {
        *self.0.entry(what.into()).or_default() += 1;
    }
    fn merge(&mut self, other: Seen) {
        for (what, count) in other.0 {
            *self.0.entry(what).or_default() += count;
        }
    }
    #[track_caller]
    fn need(&self, what: &str, least: u64) {
        let count = self.0.get(what).copied().unwrap_or_default();
        assert!(count >= least, "{what}: {count} of {least}\n{self:#?}");
    }
    /// Notes what one lookup did, and why the run ended if it did.
    fn add_lookup(&mut self, name: String, before: &Snapshot, after: &Snapshot) {
        if before.info != after.info || before.pos != after.pos {
            self.add(name);
        }
        let (before, after) = (&before.state, &after.state);
        if after.max_ops < before.max_ops {
            self.add("nested");
            if after.max_ops == 0 {
                self.add("no operations left");
            }
        }
        if after.nested_too_deep && !before.nested_too_deep {
            self.add("nested too deep");
        } else if before.successful && !after.successful {
            self.add("buffer full");
        }
    }
}

/// One font in both shapers.
struct Pair<'a> {
    face: &'a Face<'a>,
    cxx_face: &'a CxxFace<'a>,
    scale: Scale,
    rust: Buffer,
    cxx: CxxBuffer,
    seen: Seen,
    name: String,
    /// Lookups that applied, with the buffers they got; for the speed test.
    record: Option<Vec<(Snapshot, LayoutTable, u16, RawSettings)>>,
}

fn load(rust: &mut Buffer, from: &Snapshot) {
    let state = &from.state;
    assert!(rust.prepare(state.max_length as usize));
    assert!(rust.info.extend(&from.info) && rust.pos.extend(&from.pos));
    rust.idx = state.idx as usize;
    rust.max_ops = state.max_ops;
    rust.random_state = state.random_state;
    rust.digest = state.digest;
    rust.successful = state.successful;
    rust.nested_too_deep = state.nested_too_deep;
    rust.serial = state.serial;
    rust.partial_context = state.partial_context;
    rust.has_default_ignorables = state.has_default_ignorables;
    rust.has_broken_syllable = state.has_broken_syllable;
    rust.has_gpos_attachment = state.has_gpos_attachment;
}

unsafe fn settings<'a>(raw: &'a RawSettings, lookup: Table) -> LookupSettings<'a> {
    let bytes = usize::from(subtable_count(lookup)) * 24;
    LookupSettings {
        digest: raw.has_digest.then_some(raw.digest),
        subtable_digests: NonNull::new(raw.subtable_digests.cast_mut())
            .map(|first| slice::from_raw_parts(first.as_ptr(), bytes)),
        mask: raw.mask,
        auto_zwnj: raw.auto_zwnj,
        auto_zwj: raw.auto_zwj,
        random: raw.random,
        per_syllable: raw.per_syllable,
    }
}

impl Pair<'_> {
    fn new<'a>(name: &str, face: &'a Face<'a>, cxx_face: &'a CxxFace<'a>, ppem: u32) -> Pair<'a> {
        Pair {
            face,
            cxx_face,
            scale: Scale::new(33 * 64 + 21, ppem, face.upem()),
            rust: Buffer::new(),
            cxx: CxxBuffer::new(),
            seen: Seen::default(),
            name: name.into(),
            record: None,
        }
    }

    /// Applies one lookup to the C++ buffer and to a copy of it, and compares the two.
    fn apply(&mut self, table: LayoutTable, index: u16, raw: &RawSettings) {
        let before = self.cxx.snapshot();
        load(&mut self.rust, &before);
        let lookup = self.face.lookup(table, u32::from(index));
        let settings = unsafe { settings(raw, lookup) };
        apply_lookup(
            self.face,
            &self.scale,
            &mut self.rust,
            table,
            index,
            &settings,
        );
        unsafe {
            ot_lookup_apply(
                self.cxx_face.as_ptr(),
                &self.scale,
                self.cxx.as_ptr(),
                table as i32,
                index.into(),
                raw,
            )
        }
        let after = self.cxx.snapshot();
        Snapshot::from(&self.rust)
            .assert_same(&after, format_args!("{}, {table:?} {index}", self.name));
        let (kind, st) = resolve_extension(table, lookup.u16(0), subtable(lookup, 0));
        let name = format!("{table:?} {kind}.{}", st.u16(0));
        self.seen.add_lookup(name, &before, &after);
        if let Some(record) = &mut self.record {
            let raw = RawSettings { ..*raw };
            record.push((before, table, index, raw));
        }
    }

    fn propagate(&mut self) {
        let before = self.cxx.snapshot();
        load(&mut self.rust, &before);
        propagate_attachment_offsets(&mut self.rust);
        unsafe { ot_lookup_propagate(self.cxx.as_ptr()) }
        let after = self.cxx.snapshot();
        Snapshot::from(&self.rust).assert_same(&after, format_args!("{}, offsets", self.name));
        if before.pos != after.pos {
            self.seen.add("attached");
        }
    }
}

extern "C" fn hook(
    context: *mut c_void,
    _buffer: *mut CxxBufferData,
    table: i32,
    lookup: u32,
    raw: *const RawSettings,
) {
    // SAFETY: `shape` passes its `Pair`, whose C++ buffer is the one being shaped.
    unsafe {
        let pair = &mut *context.cast::<Pair>();
        match table {
            0 | 1 => pair.apply(LAYOUT_TABLES[table as usize], lookup as u16, &*raw),
            _ => pair.propagate(),
        }
    }
}

struct CxxPlan(*mut CxxPlanData);

impl CxxPlan {
    fn new(face: &CxxFace, script: Script, languages: &[u32]) -> Option<Self> {
        assert_eq!(languages.last(), Some(&0));
        let plan = unsafe { ot_lookup_plan_new(face.as_ptr(), script as u8, languages.as_ptr()) };
        (!plan.is_null()).then_some(Self(plan))
    }
}

impl Drop for CxxPlan {
    fn drop(&mut self) {
        unsafe { ot_lookup_plan_free(self.0) }
    }
}

/// Shapes `text` with the C++ main sequence, comparing each lookup on the way.
fn shape(pair: &mut Pair, plan: &CxxPlan, text: &[u32]) {
    let buffer = pair.cxx.as_ptr();
    unsafe {
        ot_lookup_shape(
            pair.cxx_face.as_ptr(),
            &pair.scale.clone(),
            plan.0,
            text.as_ptr(),
            text.len() as u32,
            buffer,
            hook,
            std::ptr::from_mut(pair).cast(),
        );
    }
    pair.seen.add("texts");
}

/// Runs `test` on every item, on a few threads.
fn parallel<T: Sync>(items: &[T], test: impl Fn(&T, &mut Seen) + Sync) -> Seen {
    let next = std::sync::atomic::AtomicUsize::new(0);
    let mut all = Seen::default();
    thread::scope(|scope| {
        let threads: Vec<_> = (0..thread::available_parallelism()
            .map_or(1, usize::from)
            .min(4))
            .map(|_| {
                scope.spawn(|| {
                    let mut seen = Seen::default();
                    while let Some(item) =
                        items.get(next.fetch_add(1, std::sync::atomic::Ordering::Relaxed))
                    {
                        test(item, &mut seen);
                    }
                    seen
                })
            })
            .collect();
        for thread in threads {
            all.merge(
                thread
                    .join()
                    .unwrap_or_else(|e| std::panic::resume_unwind(e)),
            );
        }
    });
    all
}

/// Codepoints of a script's block that `face` maps, by their part in a syllable.
struct Letters {
    consonants: Vec<u32>,
    signs: Vec<u32>,
    virama: u32,
    ra: u32,
    all: Vec<u32>,
}

impl Letters {
    fn new(face: &Face, script: Script) -> Self {
        let first = 0x0900 + 0x80 * script as u32;
        // Unicode gave nine of the ten blocks the same order.
        let (consonants, signs, virama, ra) = match script {
            Script::Sinhala => (0x1A..=0x46, 0x4A..=0x73, 0x4A, 0x3B),
            _ => (0x15..=0x39, 0x3C..=0x4C, 0x4D, 0x30),
        };
        let mapped = |range: std::ops::RangeInclusive<u32>| -> Vec<u32> {
            range
                .map(|cp| first + cp)
                .filter(|&cp| face.nominal_glyph(cp).is_some())
                .collect()
        };
        Self {
            consonants: mapped(consonants),
            signs: mapped(signs),
            virama: first + virama,
            ra: first + ra,
            all: mapped(0..=0x7F),
        }
    }

    /// A word of likely syllables, with some letters out of place.
    fn word(&self, rng: &mut Rng) -> Vec<u32> {
        const SHARED: [u32; 6] = [0x200C, 0x200D, 0x25CC, 0x0964, 0x20, 0x31];
        let mut word = Vec::new();
        for _ in 0..1 + rng.below(4) {
            if rng.one_in(8) {
                word.push(rng.pick(&self.all));
                continue;
            }
            if rng.one_in(4) {
                word.extend([self.ra, self.virama]);
            }
            for _ in 0..rng.below(3) {
                word.extend([rng.pick(&self.consonants), self.virama]);
                if rng.one_in(6) {
                    word.push(rng.pick(&SHARED));
                }
            }
            word.push(rng.pick(&self.consonants));
            for _ in 0..rng.below(3) {
                word.push(rng.pick(&self.signs));
            }
        }
        if rng.one_in(6) {
            word.insert(rng.below(word.len() + 1), rng.pick(&SHARED));
        }
        word
    }
}

/// Texts of the folder `XP_SHAPE_TEXTS`, one per line (test/ot_shaper/generate_corpus.py).
fn extra_texts() -> Vec<Vec<u32>> {
    let Some(directory) = env::var_os("XP_SHAPE_TEXTS") else {
        return Vec::new();
    };
    let mut paths: Vec<_> = fs::read_dir(&directory)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .collect();
    paths.sort();
    let texts: Vec<Vec<u32>> = paths
        .iter()
        .flat_map(|path| {
            let text = fs::read_to_string(path).unwrap();
            text.lines()
                .map(|line| line.chars().map(u32::from).collect())
                .collect::<Vec<_>>()
        })
        .collect();
    assert!(!texts.is_empty(), "XP_SHAPE_TEXTS has no texts");
    texts
}

/// Letters whose glyphs the font's GSUB lookups name, from a few lookups.
fn named_letters(rng: &mut Rng, face: &Face, letters: &Letters) -> Vec<Vec<u32>> {
    let lookups = usize::from(face.lookup_count(Gsub));
    (0..if lookups == 0 { 0 } else { 10 })
        .map(|_| {
            let index = rng.below(lookups) as u16;
            likely_glyphs(rng, face, Gsub, index)
                .into_iter()
                .filter_map(|glyph| {
                    let maps = |cp: &&u32| face.nominal_glyph(**cp) == Some(glyph);
                    letters.all.iter().find(maps).copied()
                })
                .collect()
        })
        .filter(|named: &Vec<u32>| !named.is_empty())
        .collect()
}

/// Texts for one font and script.
fn texts(face: &Face, script: Script, count: usize, extra: &[Vec<u32>]) -> Vec<Vec<u32>> {
    let mut rng = random(script as u64);
    let letters = Letters::new(face, script);
    if !letters.consonants.is_empty() && !letters.signs.is_empty() {
        let block = 0x0900 + 0x80 * script as u32..0x0980 + 0x80 * script as u32;
        let named = named_letters(&mut rng, face, &letters);
        let mut texts: Vec<_> = (0..count)
            .map(|i| match named.get(i % 3 * 7 + i / 3 % 7) {
                Some(named) => (0..1 + rng.below(14)).map(|_| rng.pick(named)).collect(),
                None => letters.word(&mut rng),
            })
            .collect();
        texts.extend(
            extra
                .iter()
                .filter(|text| text.iter().any(|cp| block.contains(cp)))
                .cloned(),
        );
        return texts;
    }
    if script != Script::Devanagari {
        return Vec::new();
    }
    // A font without Indic letters still has kerning, ligatures and marks.
    let mapped: Vec<u32> = (0x20..0x530)
        .chain(0x1E00..0x1F00)
        .filter(|&cp| face.nominal_glyph(cp).is_some())
        .collect();
    if mapped.is_empty() {
        return Vec::new();
    }
    let some = |rng: &mut Rng| match rng.below(4) {
        0 => rng.pick(&mapped),
        1 => 0x300 + rng.below(0x30) as u32,
        _ => 0x41 + rng.below(58) as u32,
    };
    (0..count)
        .map(|_| (0..1 + rng.below(12)).map(|_| some(&mut rng)).collect())
        .collect()
}

const LANGUAGES: [&[u32]; 3] = [
    &[0],
    &[u32::from_be_bytes(*b"MAR "), 0],
    &[
        u32::from_be_bytes(*b"NEP "),
        u32::from_be_bytes(*b"SAN "),
        0,
    ],
];

fn compare_texts(font: &Font, extra: &[Vec<u32>], count: usize, seen: &mut Seen) {
    let face = Face::new(&FaceTables::from_sfnt(&font.bytes).unwrap()).unwrap();
    let cxx_face = CxxFace::new(&font.bytes).unwrap();
    for script in SCRIPTS {
        let texts = texts(&face, script, count, extra);
        for (i, languages) in LANGUAGES.into_iter().enumerate() {
            if texts.is_empty() || (i > 0 && script != Script::Devanagari) {
                continue;
            }
            let plan = CxxPlan::new(&cxx_face, script, languages).unwrap();
            let name = format!("{} {script:?}", font.name);
            // With and without the pixel size that device tables are for.
            let mut pair = Pair::new(&name, &face, &cxx_face, 33 * (i as u32 % 2));
            for text in &texts {
                shape(&mut pair, &plan, text);
            }
            seen.merge(pair.seen);
        }
    }
}

#[test]
fn texts_match_after_each_lookup() {
    let extra = extra_texts();
    let seen = parallel(&all_fonts(), |font, seen| {
        compare_texts(font, &extra, 400, seen)
    });
    println!("{seen:#?}");
    for what in [
        "Gsub 4.1", "Gsub 6.3", "Gpos 2.1", "Gpos 4.1", "nested", "attached",
    ] {
        seen.need(what, 100);
    }
}

/// Glyph IDs that a lookup probably names: numbers from its subtables.
fn likely_glyphs(rng: &mut Rng, face: &Face, table: LayoutTable, index: u16) -> Vec<u32> {
    let lookup = face.lookup(table, index.into());
    let st = |i| resolve_extension(table, lookup.u16(0), subtable(lookup, i)).1;
    let count = usize::from(subtable_count(lookup)).max(1);
    // Four in a row: a ligature or a rule lists glyphs in the order it wants them.
    let mut glyphs: Vec<u32> = (0..30)
        .flat_map(|_| {
            let st = st(rng.below(count) as u16);
            let at = rng.below(st.len().clamp(2, 4_000) as usize / 2) as u32;
            (at..at + 4).map(move |at| u32::from(st.u16(2 * at)))
        })
        .filter(|&glyph| glyph < face.glyph_count())
        .collect();
    glyphs.push(rng.below(face.glyph_count().max(1) as usize) as u32);
    glyphs
}

/// A buffer as a lookup could find it, with glyphs from `glyphs`.
fn random_buffer(rng: &mut Rng, face: &Face, table: LayoutTable, glyphs: &[u32]) -> Snapshot {
    let mut buffer = Buffer::new();
    let longest = rng.pick(&[14, 14, 14, 14, 14, 14, 150]);
    let len = 1 + rng.below(longest);
    let spare = rng.pick(&[0, 1, 4, 40]);
    assert!(buffer.prepare(len + spare));
    let mut next = 0;
    for _ in 0..len {
        if rng.one_in(4) {
            next = rng.below(glyphs.len());
        }
        let glyph = glyphs[next % glyphs.len()];
        next += 1;
        let class = match face.has_glyph_classes() {
            true => face.glyph_props(glyph),
            false => rng.pick(&[2, 2, 4, 8]),
        };
        let random = rng.next();
        let unlikely = |n: u32, value: u16| if random >> n & 7 == 0 { value } else { 0 };
        assert!(buffer.info.push(GlyphInfo {
            codepoint: glyph,
            mask: rng.pick(&[!0, !0, !0, random as u32]),
            glyph_props: class | unlikely(0, 0x10) | unlikely(3, 0x20) | unlikely(6, 0x40),
            unicode_props: rng.pick(&[7, 7, 7, 12, 0x0121, 0x0221, 0x0061, 0x0020]),
            lig_props: rng.pick(&[0, 0, 0x20, 0x21, 0x22, 0x32, 0x33, random as u8]),
            syllable: rng.pick(&[0x11, 0x11, 0x11, 0x21, 0]),
            ..GlyphInfo::default()
        }));
        if table == Gpos {
            assert!(buffer.pos.push(GlyphPosition {
                x_advance: rng.below(2000) as i32,
                y_advance: rng.pick(&[0, 0, 0, -7]),
                x_offset: rng.pick(&[0, 0, 100, -100, i32::MAX, i32::MIN]),
                y_offset: rng.pick(&[0, 0, 50, -50, i32::MAX - 9]),
                attach_chain: rng.pick(&[0, 0, 0, 0, 1, -1, -2, 300]),
                attach_type: rng.pick(&[0, 1, 2, 2]),
            }));
        }
    }
    buffer.refresh_digest();
    buffer.max_ops = rng.pick(&[1024, 1024, 1024, 0, 1, 2, 5, 11]);
    buffer.random_state = 1 + rng.next() as u32 % 2_147_483_646;
    buffer.serial = rng.next() as u8;
    buffer.has_gpos_attachment = rng.one_in(2);
    Snapshot::from(&buffer)
}

/// Every lookup of a font on random buffers with random settings, and "would substitute" too.
fn compare_lookups(name: &str, bytes: &[u8], rounds: usize, rng: &mut Rng, seen: &mut Seen) {
    let Some(tables) = FaceTables::from_sfnt(bytes) else {
        return;
    };
    let (Some(face), Some(cxx_face)) = (Face::new(&tables), CxxFace::new(bytes)) else {
        return;
    };
    let mut pair = Pair::new(name, &face, &cxx_face, rng.pick(&[0, 9, 12, 33]));
    // Half a unit per font unit or an odd number of halves: offsets that end in .5, both signs.
    let upem = i32::from(face.upem());
    let scale = rng.pick(&[2133, upem / 2, upem / 2 * 3, 1000 * upem]);
    pair.scale = Scale::new(scale, pair.scale.x_ppem, face.upem());
    for table in LAYOUT_TABLES {
        // A damaged count can name far more lookups than there are.
        for index in 0..face.lookup_count(table).min(400) {
            let digest = lookup_digest(&face, table, index);
            let count = usize::from(subtable_count(face.lookup(table, index.into())));
            let mut subtables = xp_shape::list::List::new();
            assert!(subtables.reserve(count * 24));
            assert!(append_subtable_digests(&face, table, index, &mut subtables));
            for _ in 0..rounds {
                let glyphs = likely_glyphs(rng, &face, table, index);
                let filtered = rng.one_in(2) && count > 0;
                let raw = RawSettings {
                    digest,
                    subtable_digests: if filtered { subtables.as_ptr() } else { null() },
                    mask: rng.pick(&[!0, 1, 2, 0xFF, 0xFF00, 0]),
                    has_digest: filtered,
                    auto_zwnj: rng.one_in(2),
                    auto_zwj: rng.one_in(2),
                    random: rng.one_in(2),
                    per_syllable: rng.one_in(2),
                };
                pair.cxx.set(&random_buffer(rng, &face, table, &glyphs));
                pair.apply(table, index, &raw);
                if table == Gpos {
                    pair.propagate();
                    continue;
                }
                for _ in 0..4 {
                    let text: Vec<_> = (0..rng.below(5)).map(|_| rng.pick(&glyphs)).collect();
                    let zero_context = rng.one_in(2);
                    let would = unsafe {
                        ot_lookup_would(
                            cxx_face.as_ptr(),
                            index.into(),
                            &digest,
                            text.as_ptr(),
                            text.len() as u32,
                            zero_context,
                        )
                    };
                    assert_eq!(
                        would_substitute(&face, index, &digest, &text, zero_context),
                        would,
                        "{name}, lookup {index}, {text:?}"
                    );
                    if would {
                        let lookup = face.lookup(Gsub, index.into());
                        let (kind, _) = resolve_extension(Gsub, lookup.u16(0), subtable(lookup, 0));
                        pair.seen.add(format!("would {kind}"));
                    }
                }
            }
        }
    }
    seen.merge(pair.seen);
}

#[test]
fn lookups_of_fonts_match_on_random_buffers() {
    let fonts: Vec<_> = all_fonts().into_iter().zip(100..).collect();
    let seen = parallel(&fonts, |(font, seed), seen| {
        compare_lookups(&font.name, &font.bytes, 200, &mut random(*seed), seen)
    });
    println!("{seen:#?}");
    for what in [
        "Gsub 1.2", "Gsub 2.1", "Gsub 4.1", "Gpos 2.1", "Gpos 4.1", "Gpos 6.1", "nested",
    ] {
        seen.need(what, 100);
    }
}

const DAMAGED_TABLES: [&[u8; 4]; 3] = [b"GSUB", b"GPOS", b"GDEF"];

#[test]
fn damaged_fonts_match() {
    let fonts = layout_fonts();
    let seeds: Vec<u64> = (0..600).collect();
    let seen = parallel(&seeds, |&seed, seen| {
        let mut rng = random(seed);
        let font = &fonts[seed as usize % fonts.len()];
        let mut bytes = font.bytes.clone();
        damage(&mut bytes, &mut rng, &DAMAGED_TABLES);
        let name = format!("{}, damaged with seed {seed}", font.name);
        compare_lookups(&name, &bytes, 3, &mut rng, seen);
    });
    println!("{seen:#?}");
    for what in ["Gsub 4.1", "Gsub 5.3", "Gpos 4.1", "nested"] {
        seen.need(what, 30);
    }
}

/// Fonts made to nest deeply and to have every lookup type and format.
#[test]
fn random_fonts_match() {
    let seeds: Vec<u64> = (0..env_count("XP_SHAPE_RANDOM_FONTS", 3_000)).collect();
    let seen = parallel(&seeds, |&seed, seen| {
        let mut rng = random(seed ^ 0xF0_4715);
        let Some(mut font) = random_font(&mut rng, seed % 2 == 0) else {
            seen.add("font too large");
            return;
        };
        let name = format!("random font {seed}");
        if seed % 3 == 0 {
            damage(&mut font, &mut rng, &DAMAGED_TABLES);
        }
        compare_lookups(&name, &font, 12, &mut rng, seen);

        let face = Face::new(&FaceTables::from_sfnt(&font).unwrap()).unwrap();
        let cxx_face = CxxFace::new(&font).unwrap();
        let Some(plan) = CxxPlan::new(&cxx_face, Script::Devanagari, &[0]) else {
            seen.add("no plan");
            return;
        };
        let mut pair = Pair::new(&name, &face, &cxx_face, 33);
        for text in texts(&face, Script::Devanagari, 42, &[]) {
            shape(&mut pair, &plan, &text);
        }
        seen.merge(pair.seen);
    });
    println!("{seen:#?}");
    let formats = [
        "Gsub 1.1",
        "Gsub 1.2",
        "Gsub 2.1",
        "Gsub 3.1",
        "Gsub 4.1",
        "Gsub 5.1",
        "Gsub 5.2",
        "Gsub 5.3",
        "Gsub 6.1",
        "Gsub 6.2",
        "Gsub 6.3",
        "Gsub 8.1",
        "Gpos 1.1",
        "Gpos 1.2",
        "Gpos 2.1",
        "Gpos 2.2",
        "Gpos 3.1",
        "Gpos 4.1",
        "Gpos 5.1",
        "Gpos 6.1",
        "Gpos 7.1",
        "Gpos 7.2",
        "Gpos 7.3",
        "Gpos 8.1",
        "Gpos 8.2",
        "Gpos 8.3",
        "would 1",
        "would 2",
        "would 3",
        "would 4",
        "would 5",
        "would 6",
        "would 8",
        "nested",
        "attached",
        "nested too deep",
        "buffer full",
        "no operations left",
    ];
    for what in formats {
        seen.need(what, 100);
    }
}

/// Rules about as long as the list of match positions, which a nested lookup makes longer.
#[test]
fn long_rules_match() {
    let mut seen = Seen::default();
    for input in 58..=65 {
        for copies in [0, 1, 2, 3, 4, 7] {
            for (grown, changed) in [(0, input - 1), (3, input), (input - 1, input + 1), (9, 5)] {
                let bytes = long_rule_font(input, grown, copies, changed);
                let face = Face::new(&FaceTables::from_sfnt(&bytes).unwrap()).unwrap();
                let cxx_face = CxxFace::new(&bytes).unwrap();
                let name = format!("rule of {input}, {copies} copies at {grown}, then {changed}");
                let mut pair = Pair::new(&name, &face, &cxx_face, 0);
                let mut buffer = Buffer::new();
                assert!(buffer.prepare(200));
                for _ in 0..70 {
                    assert!(buffer.info.push(GlyphInfo {
                        codepoint: 1,
                        mask: 1,
                        ..GlyphInfo::default()
                    }));
                }
                buffer.max_ops = 100;
                pair.cxx.set(&Snapshot::from(&buffer));
                let raw = RawSettings {
                    digest: Digest::ANY,
                    subtable_digests: null(),
                    mask: 1,
                    has_digest: false,
                    auto_zwnj: true,
                    auto_zwj: true,
                    random: false,
                    per_syllable: false,
                };
                pair.apply(Gsub, 0, &raw);
                seen.merge(pair.seen);
            }
        }
    }
    // Rules of 65 glyphs never match, and one glyph copied once changes nothing.
    seen.need("nested", 7 * 6 * 4);
}

fn env_count(name: &str, default: u64) -> u64 {
    env::var(name).map_or(default, |count| count.parse().expect(name))
}

/// "Would substitute" through a whole plan, as the Indic shaper asks.
fn compare_plan(
    name: &str,
    (face, cxx_face): (&Face, &CxxFace),
    script: Script,
    sequences: &[Vec<u32>],
    seen: &mut Seen,
) {
    const FEATURES: [WouldFeature; 5] = [
        WouldFeature::Rphf,
        WouldFeature::Pref,
        WouldFeature::Blwf,
        WouldFeature::Pstf,
        WouldFeature::Vatu,
    ];
    let mut plan = Plan::new();
    let planned = plan.load(face, script, &[]) || plan.build(face, script, &[]);
    let cxx_plan = CxxPlan::new(cxx_face, script, &[0]);
    assert_eq!(
        planned,
        cxx_plan.is_some(),
        "{name}: whether there is a plan"
    );
    let Some(cxx_plan) = cxx_plan else {
        return;
    };
    for glyphs in sequences {
        for feature in FEATURES {
            let cxx = unsafe {
                ot_lookup_plan_would(
                    cxx_plan.0,
                    cxx_face.as_ptr(),
                    feature as u8,
                    glyphs.as_ptr(),
                    glyphs.len() as u32,
                )
            };
            let rust = plan.would_substitute(face, feature, glyphs);
            assert_eq!(rust, cxx, "{name}, {feature:?} {glyphs:?}");
            seen.add(format!("{feature:?} {rust}"));
        }
    }
}

#[test]
fn plans_answer_the_same() {
    let seen = parallel(&all_fonts(), |font, seen| {
        let face = Face::new(&FaceTables::from_sfnt(&font.bytes).unwrap()).unwrap();
        let cxx_face = CxxFace::new(&font.bytes).unwrap();
        for script in SCRIPTS {
            let letters = Letters::new(&face, script);
            let Some(virama) = face.nominal_glyph(letters.virama) else {
                continue;
            };
            let glyphs = letters
                .consonants
                .iter()
                .filter_map(|&cp| face.nominal_glyph(cp));
            let sequences: Vec<_> = glyphs
                .flat_map(|glyph| {
                    [
                        vec![glyph, virama],
                        vec![virama, glyph],
                        vec![virama, glyph, virama],
                    ]
                })
                .collect();
            compare_plan(&font.name, (&face, &cxx_face), script, &sequences, seen);
        }
    });
    println!("{seen:#?}");
    seen.need("Rphf true", 1);
    seen.need("Blwf true", 1);
}

#[test]
fn plans_of_random_fonts_answer_the_same() {
    let seeds: Vec<u64> = (0..1_000).collect();
    let seen = parallel(&seeds, |&seed, seen| {
        let mut rng = random(seed ^ 0x9_1A25);
        let Some(font) = random_font(&mut rng, true) else {
            return;
        };
        let face = Face::new(&FaceTables::from_sfnt(&font).unwrap()).unwrap();
        let cxx_face = CxxFace::new(&font).unwrap();
        let sequences: Vec<Vec<u32>> = (0..60)
            .map(|_| {
                let index = rng.below(face.lookup_count(Gsub).into()) as u16;
                let glyphs = likely_glyphs(&mut rng, &face, Gsub, index);
                let at = rng.below(glyphs.len());
                glyphs[at..].iter().take(rng.below(5)).copied().collect()
            })
            .collect();
        let name = format!("random font {seed}");
        compare_plan(
            &name,
            (&face, &cxx_face),
            Script::Devanagari,
            &sequences,
            seen,
        );
    });
    println!("{seen:#?}");
    for feature in ["Rphf", "Pref", "Blwf", "Pstf", "Vatu"] {
        seen.need(&format!("{feature} true"), 1_000);
    }
}

/// Time of all lookups of the project's texts in both shapers. Run it alone and optimised:
/// `cargo test --release --test lookup -- --ignored --nocapture lookup_speed`.
#[test]
#[ignore = "a measurement"]
fn lookup_speed() {
    let mut distinct = HashSet::new();
    let extra = extra_texts();
    let (mut cxx_total, mut rust_total) = (0.0, 0.0);
    for font in all_fonts() {
        let face = Face::new(&FaceTables::from_sfnt(&font.bytes).unwrap()).unwrap();
        let cxx_face = CxxFace::new(&font.bytes).unwrap();
        if !distinct.insert(font.name.clone()) || face.nominal_glyph(0x94D).is_none() {
            continue;
        }
        let plan = CxxPlan::new(&cxx_face, Script::Devanagari, &[0]).unwrap();
        let mut pair = Pair::new(&font.name, &face, &cxx_face, 33);
        pair.record = Some(Vec::new());
        for text in texts(&face, Script::Devanagari, 2_000, &extra)
            .iter()
            .take(4_000)
        {
            shape(&mut pair, &plan, text);
        }
        let calls = pair.record.take().unwrap();
        if calls.is_empty() {
            continue;
        }
        let mut best = [f64::MAX; 2];
        for _ in 0..7 {
            let mut time = [0.0; 2];
            for (before, table, index, raw) in &calls {
                let settings = unsafe { settings(raw, face.lookup(*table, (*index).into())) };
                pair.cxx.set(before);
                let start = std::time::Instant::now();
                let (f, b) = (cxx_face.as_ptr(), pair.cxx.as_ptr());
                unsafe { ot_lookup_apply(f, &pair.scale, b, *table as i32, (*index).into(), raw) }
                time[0] += start.elapsed().as_secs_f64();
                load(&mut pair.rust, before);
                let start = std::time::Instant::now();
                apply_lookup(
                    &face,
                    &pair.scale,
                    &mut pair.rust,
                    *table,
                    *index,
                    &settings,
                );
                time[1] += start.elapsed().as_secs_f64();
            }
            for (best, time) in best.iter_mut().zip(time) {
                *best = best.min(time);
            }
        }
        let [cxx_time, rust_time] = best.map(|seconds| seconds * 1e3);
        println!(
            "{}: {} lookups, C++ {cxx_time:.2} ms, Rust {rust_time:.2} ms, {:+.1} %",
            font.name,
            calls.len(),
            (rust_time / cxx_time - 1.0) * 100.0
        );
        cxx_total += cxx_time;
        rust_total += rust_time;
    }
    println!("all: {:+.1} %", (rust_total / cxx_total - 1.0) * 100.0);
}
