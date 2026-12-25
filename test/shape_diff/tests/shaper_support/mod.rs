//! Shared by tests/shaper.rs, tests/shaper_heap.rs and examples/shaper_speed.rs: the phases of
//! the C++ sequence, the C++ lookups for the Rust sequence, fonts with changes, and texts.
#![allow(dead_code)]

use shape_diff::{
    table_range, CxxBuffer, CxxBufferData, CxxFace, CxxFaceData, CxxPlan, CxxPlanData, Rng,
    Snapshot, State, SCRIPTS,
};
use std::{cell::RefCell, env};
use xp_shape::{
    buffer::{gc, Buffer, GlyphInfo, RunContext},
    categories::icat,
    digest::Digest,
    face::{Face, FaceTables, Scale},
    lookup_type::LayoutTable,
    plan::{filters::LookupSettings, Plan, Script},
    shaper::{unicode::char_data, Lookups},
};

#[repr(C)]
pub struct RawSettings {
    digest: Digest,
    subtable_digests: *const u8,
    mask: u32,
    has_digest: bool,
    auto_zwnj: bool,
    auto_zwj: bool,
    random: bool,
    per_syllable: bool,
}

extern "C" {
    pub fn shaper_set_unicode_props(info: *mut GlyphInfo, buffer: *mut CxxBufferData);
    pub fn shaper_max_run_length(buffer: *const CxxBufferData) -> u32;
    pub fn shaper_vowel_constraints(script: u8, buffer: *mut CxxBufferData);
    pub fn shaper_normalize(
        face: *const CxxFaceData,
        plan: *const CxxPlanData,
        buffer: *mut CxxBufferData,
    );
    pub fn shaper_setup_masks(shaper: u8, buffer: *mut CxxBufferData);
    pub fn shaper_run_pause(
        pause: u8,
        face: *const CxxFaceData,
        plan: *const CxxPlanData,
        buffer: *mut CxxBufferData,
    );
    pub fn shaper_before_lookups(
        face: *const CxxFaceData,
        plan: *const CxxPlanData,
        codepoints: *const u32,
        count: u32,
        buffer: *mut CxxBufferData,
    );
    fn shaper_shape(
        face: *const CxxFaceData,
        scale: *const Scale,
        plan: *const CxxPlanData,
        codepoints: *const u32,
        count: u32,
        buffer: *mut CxxBufferData,
        before: u32,
        after: u32,
        partial: bool,
    ) -> bool;
    fn shaper_apply_lookup(
        face: *const CxxFaceData,
        scale: *const Scale,
        buffer: *mut CxxBufferData,
        table: i32,
        index: u32,
        settings: *const RawSettings,
    );
    fn shaper_would_substitute(
        face: *const CxxFaceData,
        index: u32,
        digest: *const Digest,
        glyphs: *const u32,
        count: u32,
        zero_context: bool,
    ) -> bool;
    fn shaper_propagate_attachment_offsets(buffer: *mut CxxBufferData);
    fn shaper_reorder_for_display(text: *const u8, length: *mut usize) -> *const u8;
}

/// The C++ `indicReorderForDisplay`: `None` when it leaves the text as it is.
pub fn cxx_reorder(text: &[u8]) -> Option<Vec<u8>> {
    let text = [text, &[0]].concat();
    let mut length = 0;
    unsafe {
        let out = shaper_reorder_for_display(text.as_ptr(), &mut length);
        (!out.is_null()).then(|| std::slice::from_raw_parts(out, length).to_vec())
    }
}

/// Gives a Rust buffer the contents of a C++ one, within its reservation.
pub fn restore(buffer: &mut Buffer, from: &Snapshot) {
    let State {
        idx,
        max_length,
        max_ops,
        random_state,
        digest,
        successful,
        nested_too_deep,
        serial,
        partial_context,
        has_default_ignorables,
        has_broken_syllable,
        has_gpos_attachment,
    } = from.state;
    buffer.info.clear();
    buffer.pos.clear();
    assert!(buffer.info.extend(&from.info) && buffer.pos.extend(&from.pos));
    buffer.idx = idx as usize;
    buffer.max_length = max_length as usize;
    buffer.max_ops = max_ops;
    buffer.random_state = random_state;
    buffer.digest = digest;
    buffer.successful = successful;
    buffer.nested_too_deep = nested_too_deep;
    buffer.serial = serial;
    buffer.partial_context = partial_context;
    buffer.has_default_ignorables = has_default_ignorables;
    buffer.has_broken_syllable = has_broken_syllable;
    buffer.has_gpos_attachment = has_gpos_attachment;
}

/// The C++ lookups on Rust buffers.
pub struct CxxLookups<'a> {
    pub face: &'a CxxFace<'a>,
    buffer: RefCell<CxxBuffer>,
}

impl<'a> CxxLookups<'a> {
    pub fn new(face: &'a CxxFace<'a>) -> Self {
        Self {
            face,
            buffer: RefCell::default(),
        }
    }
    pub fn apply_to(
        &self,
        scale: &Scale,
        buffer: &mut CxxBuffer,
        table: LayoutTable,
        index: u16,
        settings: &LookupSettings,
    ) {
        let raw = RawSettings {
            digest: settings.digest.unwrap_or_default(),
            subtable_digests: settings
                .subtable_digests
                .map_or(std::ptr::null(), <[u8]>::as_ptr),
            mask: settings.mask,
            has_digest: settings.digest.is_some(),
            auto_zwnj: settings.auto_zwnj,
            auto_zwj: settings.auto_zwj,
            random: settings.random,
            per_syllable: settings.per_syllable,
        };
        unsafe {
            shaper_apply_lookup(
                self.face.as_ptr(),
                scale,
                buffer.as_ptr(),
                table as i32,
                index.into(),
                &raw,
            )
        }
    }
}

impl Lookups for CxxLookups<'_> {
    fn apply_lookup(
        &self,
        _: &Face,
        scale: &Scale,
        buffer: &mut Buffer,
        table: LayoutTable,
        index: u16,
        settings: &LookupSettings,
    ) {
        let mut cxx = self.buffer.borrow_mut();
        cxx.set(&Snapshot::from(&*buffer));
        self.apply_to(scale, &mut cxx, table, index, settings);
        restore(buffer, &cxx.snapshot());
    }

    fn would_substitute(
        &self,
        _: &Face,
        index: u16,
        digest: &Digest,
        glyphs: &[u32],
        zero_context: bool,
    ) -> bool {
        unsafe {
            shaper_would_substitute(
                self.face.as_ptr(),
                index.into(),
                digest,
                glyphs.as_ptr(),
                glyphs.len() as u32,
                zero_context,
            )
        }
    }

    fn propagate_attachment_offsets(&self, buffer: &mut Buffer) {
        let mut cxx = self.buffer.borrow_mut();
        cxx.set(&Snapshot::from(&*buffer));
        unsafe { shaper_propagate_attachment_offsets(cxx.as_ptr()) };
        restore(buffer, &cxx.snapshot());
    }
}

pub fn cxx_shape(
    face: &CxxFace,
    scale: &Scale,
    plan: &CxxPlan,
    text: &[u32],
    buffer: &mut CxxBuffer,
    context: RunContext,
) -> bool {
    unsafe {
        shaper_shape(
            face.as_ptr(),
            scale,
            plan.as_ptr(),
            text.as_ptr(),
            text.len() as u32,
            buffer.as_ptr(),
            context.before as u32,
            context.after as u32,
            context.partial,
        )
    }
}

/// The same font for both shapers.
pub struct Faces<'a> {
    pub rust: Face<'a>,
    pub cxx: CxxFace<'a>,
}

impl<'a> Faces<'a> {
    pub fn new(font: &'a [u8]) -> Option<Self> {
        let cxx = CxxFace::new(font);
        let rust = FaceTables::from_sfnt(font).and_then(|tables| Face::new(&tables));
        assert_eq!(rust.is_some(), cxx.is_some());
        Some(Self {
            rust: rust?,
            cxx: cxx?,
        })
    }

    /// The plans that both shapers make, loaded when the font stores one. `None` if refused.
    pub fn plans(&self, script: Script, language: &[u32; 4]) -> Option<(Plan, CxxPlan)> {
        let (mut rust, mut cxx) = (Plan::new(), CxxPlan::new());
        let loaded = rust.load(&self.rust, script, language);
        assert_eq!(loaded, cxx.load(&self.cxx, script, language));
        if !loaded {
            let built = rust.build(&self.rust, script, language);
            assert_eq!(built, cxx.build(&self.cxx, script, language));
            if !built {
                return None;
            }
        }
        Some((rust, cxx))
    }

    pub fn draws(&self, script: Script) -> bool {
        let ka = if script == Script::Sinhala {
            0x0D9A
        } else {
            block(script) + 0x15
        };
        self.rust.nominal_glyph(ka).is_some()
    }
}

pub fn block(script: Script) -> u32 {
    0x0900 + 0x80 * script as u32
}

/// The font with another table `tag`, put at its end.
pub fn with_table(font: &[u8], tag: &[u8; 4], table: &[u8]) -> Vec<u8> {
    let mut out = font.to_vec();
    let count = usize::from(u16::from_be_bytes([font[4], font[5]]));
    let record = (0..count)
        .map(|i| 12 + 16 * i)
        .find(|&at| &font[at..at + 4] == tag)
        .unwrap();
    out[record + 8..record + 12].copy_from_slice(&(font.len() as u32).to_be_bytes());
    out[record + 12..record + 16].copy_from_slice(&(table.len() as u32).to_be_bytes());
    out.extend(table);
    out
}

/// The font with script tags of version 2 (dev2, ...) that end in `version` instead: '3' lets
/// the Universal Shaping Engine shape them, '0' leaves the old tags (deva, ...). The lists stay
/// sorted.
pub fn with_script_version(font: &[u8], version: u8) -> Vec<u8> {
    let mut out = font.to_vec();
    for table in [b"GSUB", b"GPOS"] {
        let Some((start, _)) = table_range(font, table) else {
            continue;
        };
        let u16_at = |at: usize| usize::from(u16::from_be_bytes([font[at], font[at + 1]]));
        let list = start + u16_at(start + 4);
        for record in (0..u16_at(list)).map(|i| list + 2 + 6 * i) {
            if out[record + 3] == b'2' {
                out[record + 3] = version;
            }
        }
    }
    out
}

/// A Devanagari font as one of `script`: its characters and its script tags. So every script
/// has lookups. With `pref` the font has that feature instead of `blwf`.
pub fn as_script(font: &[u8], script: Script, pref: bool) -> Vec<u8> {
    let tags = [
        b"dev2deva",
        b"bng2beng",
        b"gur2guru",
        b"gjr2gujr",
        b"ory2orya",
        b"tml2taml",
        b"tel2telu",
        b"knd2knda",
        b"mlm2mlym",
        b"sin2sinh",
    ];
    let mut out = font.to_vec();
    let mut rename = |list: usize, from: &[u8], to: &[u8]| {
        let count = usize::from(u16::from_be_bytes([out[list], out[list + 1]]));
        for record in (0..count).map(|i| list + 2 + 6 * i) {
            if &out[record..record + 4] == from {
                out[record..record + 4].copy_from_slice(to);
            }
        }
    };
    for table in [b"GSUB", b"GPOS"] {
        let start = table_range(font, table).unwrap().0;
        let list = |at: usize| start + usize::from(u16::from_be_bytes([font[at], font[at + 1]]));
        let (new, old) = tags[script as usize].split_at(4);
        // The list stays sorted.
        rename(list(start + 4), b"dev2", new.min(old));
        rename(list(start + 4), b"deva", new.max(old));
        if pref {
            rename(list(start + 6), b"blwf", b"pref");
        }
    }
    let tables = FaceTables::from_sfnt(font).unwrap();
    let face = Face::new(&tables).unwrap();
    let first = block(script);
    // The Sinhala block has another order; its letters get other glyphs, which is as good.
    let cmap = cmap(|cp| {
        let same = if (first..first + 0x80).contains(&cp) {
            cp - first + 0x0900
        } else {
            cp
        };
        face.nominal_glyph(same)
    });
    with_table(&out, b"cmap", &cmap)
}

/// A character map with the glyph that `glyph` gives each character the shaper knows.
pub fn cmap(glyph: impl Fn(u32) -> Option<u32>) -> Vec<u8> {
    let characters = (0x20..0x7F)
        .chain(0x0900..0x0E00)
        .chain([ZWNJ, ZWJ, CIRCLE]);
    let groups: Vec<u8> = characters
        .filter_map(|cp| Some([cp, cp, glyph(cp)?].map(u32::to_be_bytes).concat()))
        .flatten()
        .collect();
    let mut out = [0u16, 1, 3, 10, 0, 12, 12, 0]
        .map(u16::to_be_bytes)
        .concat();
    for value in [16 + groups.len() as u32, 0, groups.len() as u32 / 12] {
        out.extend(value.to_be_bytes());
    }
    out.extend(groups);
    out
}

/// A character map with the font's own glyphs, without one in `rate` of them. Some fonts lack
/// the dotted circle, the space, parts of letters or whole letters. The joiners may
/// have any glyph, also that of a mark.
pub fn cmap_with_holes(face: &Face, rng: &Rng, rate: usize) -> Vec<u8> {
    cmap(|cp| {
        if matches!(cp, ZWNJ | ZWJ) && rng.one_in(2) {
            return Some(rng.below(face.glyph_count() as usize) as u32);
        }
        let glyph = face.nominal_glyph(cp).filter(|_| !rng.one_in(rate))?;
        // Rarely more than a glyph index holds.
        Some(glyph + if rng.one_in(500) { 0x1_0000 } else { 0 })
    })
}

/// The characters of a script by kind.
pub struct Letters {
    all: Vec<u32>,
    consonants: Vec<u32>,
    vowels: Vec<u32>,
    signs: Vec<u32>,
    virama: u32,
    ra: u32,
}

const ZWNJ: u32 = 0x200C;
const ZWJ: u32 = 0x200D;
const CIRCLE: u32 = 0x25CC;

impl Letters {
    pub fn new(script: Script) -> Self {
        let first = block(script);
        let all: Vec<u32> = (first..first + 0x80)
            .filter(|&cp| char_data(cp).gen_cat != gc::UNASSIGNED)
            .collect();
        let of = |keep: &dyn Fn(u32) -> bool| all.iter().copied().filter(|&cp| keep(cp)).collect();
        let is_letter = |cp| char_data(cp).gen_cat == gc::OTHER_LETTER;
        let is_vowel = |cp| match script {
            Script::Sinhala => cp < 0x0D9A,
            _ => char_data(cp).indic_category == icat::V,
        };
        Self {
            consonants: of(&|cp| is_letter(cp) && !is_vowel(cp)),
            vowels: of(&|cp| is_letter(cp) && is_vowel(cp)),
            signs: of(&|cp| gc::is_mark(char_data(cp).gen_cat)),
            virama: if script == Script::Sinhala {
                0x0DCA
            } else {
                first + 0x4D
            },
            ra: if script == Script::Sinhala {
                0x0DBB
            } else {
                first + 0x30
            },
            all,
        }
    }

    /// Each character, each consonant and vowel with each sign, conjuncts, reph forms and
    /// joiners, as test/ot_shaper/generate_corpus.py makes them.
    pub fn syllables(&self) -> Vec<Vec<u32>> {
        let mut out: Vec<Vec<u32>> = self.all.iter().map(|&c| vec![c]).collect();
        let h = self.virama;
        let mut add = |text: &[u32]| out.push(text.to_vec());
        for &c in self.consonants.iter().chain(&self.vowels) {
            for &s in &self.signs {
                add(&[c, s]);
            }
        }
        for &a in &self.consonants {
            add(&[a, h]);
            add(&[a, h, ZWJ]);
            add(&[a, h, ZWNJ]);
            add(&[self.ra, h, ZWJ, a]);
            add(&[self.ra, h, a]);
            for &s in &self.signs {
                add(&[self.ra, h, a, s]);
            }
            for &b in &self.consonants {
                add(&[a, h, b]);
            }
        }
        for &a in self.consonants.iter().take(12) {
            for &b in &self.consonants {
                add(&[a, h, ZWJ, b]);
                add(&[a, h, ZWNJ, b]);
                add(&[a, ZWJ, h, b]);
                for &s in self.signs.iter().skip(3).take(8) {
                    add(&[a, h, b, s]);
                }
            }
            for &b in self.consonants.iter().take(12) {
                for &c in self.consonants.iter().take(20) {
                    add(&[a, h, b, h, c]);
                }
                for &s in self.signs.iter().skip(3).take(8) {
                    add(&[self.ra, h, a, h, b, s]);
                }
            }
        }
        out
    }

    /// Characters in any order: lone marks, broken syllables, long runs of the same.
    pub fn random(&self, rng: &Rng) -> Vec<u32> {
        let length = match rng.below(20) {
            0 => 20 + rng.below(80),
            1..=4 => 8 + rng.below(16),
            _ => 1 + rng.below(8),
        };
        // Sometimes a few characters only, again and again.
        let few: Vec<u32> = (0..3).map(|_| rng.pick(&self.all)).collect();
        let repeat = rng.one_in(6);
        let one = || match rng.below(24) {
            _ if repeat => rng.pick(&few),
            0..=6 => rng.pick(&self.consonants),
            7..=11 => rng.pick(&self.signs),
            12..=15 => self.virama,
            16 => rng.pick(&self.vowels),
            17 => self.ra,
            18 => ZWJ,
            19 => ZWNJ,
            20 => rng.pick(&[
                CIRCLE, 0x0964, 0x0951, 0x20, 0x31, 0x0307, 0x4E00, 0x1F600, 0x034F,
            ]),
            // A character of another script, or an unassigned one.
            21 => 0x0900 + rng.below(0x500) as u32,
            _ => rng.pick(&self.all),
        };
        (0..length).map(|_| one()).collect()
    }
}

pub fn letters() -> Vec<Letters> {
    SCRIPTS.iter().map(|&script| Letters::new(script)).collect()
}

/// Some codepoints at the ends as context, or none.
pub fn random_context(rng: &Rng, length: usize) -> RunContext {
    if !rng.one_in(3) {
        return RunContext::default();
    }
    RunContext {
        before: rng.below(length + 2) / (1 + rng.below(3)),
        after: rng.below(length + 2) / (1 + rng.below(3)),
        partial: rng.one_in(2),
    }
}

/// `XP_SHAPE_ROUNDS` multiplies the number of random texts and fonts.
pub fn rounds() -> usize {
    env::var("XP_SHAPE_ROUNDS").map_or(1, |n| n.parse().expect("XP_SHAPE_ROUNDS"))
}
