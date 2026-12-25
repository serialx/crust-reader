//! Links the C++ reference shaper (`test/shaper_reference/OtShaper`) into Rust tests of `xp-shape`.
//!
//! Each unit adds its own `bridge/<name>.cpp` with C functions around the reference, declares
//! them in its own `tests/<name>.rs`, and shares what is here: fonts, faces, buffers and a
//! repeatable random source.

use std::{
    cell::Cell,
    env, fmt, fs,
    marker::PhantomData,
    path::{Path, PathBuf},
    ptr::NonNull,
    slice,
};
use xp_shape::{
    buffer::{Buffer, GlyphInfo, GlyphPosition},
    categories::INDIC_CONFIGS,
    digest::{Digest, DIGEST_BYTES},
    face::{subtable_count, Face},
    heap::HeapCheck,
    lookup_type::LAYOUT_TABLES,
    plan::{Plan, PlannedLookup, Script, Stage, WouldFeature},
    table::Table,
};

#[repr(C)]
pub struct CxxFaceData {
    _opaque: [u8; 0],
}
#[repr(C)]
pub struct CxxBufferData {
    _opaque: [u8; 0],
}

/// A table view as C++ returns it.
#[derive(Clone, Copy, Debug)]
#[repr(C)]
pub struct RawTable {
    pub data: *const u8,
    pub length: u32,
}

impl RawTable {
    pub const NONE: Self = Self {
        data: std::ptr::null(),
        length: 0,
    };
    /// Whether both view the same bytes. The tables must come from the same font bytes.
    pub fn is(&self, table: Table) -> bool {
        self.length == table.len()
            && (table.is_empty() || std::ptr::eq(self.data, table.data().as_ptr()))
    }
}

/// Everything in a buffer but its lists.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(C)]
pub struct State {
    pub idx: u32,
    pub max_length: u32,
    pub max_ops: i32,
    pub random_state: u32,
    pub digest: Digest,
    pub successful: bool,
    pub nested_too_deep: bool,
    pub serial: u8,
    pub partial_context: bool,
    pub has_default_ignorables: bool,
    pub has_broken_syllable: bool,
    pub has_gpos_attachment: bool,
}

#[repr(C)]
struct Lists {
    info: *const GlyphInfo,
    info_count: usize,
    pos: *const GlyphPosition,
    pos_count: usize,
}

extern "C" {
    fn ot_layouts(out: *mut u32) -> usize;
    fn ot_set_heap_check(check: Option<extern "C" fn(usize) -> bool>);
    fn ot_face_new(font: *const u8, length: u32) -> *mut CxxFaceData;
    fn ot_face_free(face: *mut CxxFaceData);
    fn ot_buffer_new() -> *mut CxxBufferData;
    fn ot_buffer_free(buffer: *mut CxxBufferData);
    fn ot_buffer_set(buffer: *mut CxxBufferData, state: *const State, lists: *const Lists);
    fn ot_buffer_get(buffer: *const CxxBufferData, state: *mut State, lists: *mut Lists);
}

/// Sizes and offsets that C++ gives the shared types, in the order of `ot_layouts`.
pub fn cxx_layouts() -> Vec<u32> {
    let mut out = [0; 64];
    let count = unsafe { ot_layouts(out.as_mut_ptr()) };
    out[..count].to_vec()
}

/// Sets the heap check of both shapers. It is global: a test binary that uses it must not run
/// two tests at once.
pub fn set_heap_checks(cxx: Option<extern "C" fn(usize) -> bool>, rust: Option<HeapCheck>) {
    unsafe { ot_set_heap_check(cxx) };
    xp_shape::heap::set_heap_check(rust);
}

/// A C++ `Face` over borrowed font bytes.
pub struct CxxFace<'a>(NonNull<CxxFaceData>, PhantomData<&'a [u8]>);

impl<'a> CxxFace<'a> {
    pub fn new(font: &'a [u8]) -> Option<Self> {
        let face = unsafe { ot_face_new(font.as_ptr(), font.len() as u32) };
        NonNull::new(face).map(|face| Self(face, PhantomData))
    }
    pub fn as_ptr(&self) -> *const CxxFaceData {
        self.0.as_ptr()
    }
}

impl Drop for CxxFace<'_> {
    fn drop(&mut self) {
        unsafe { ot_face_free(self.0.as_ptr()) }
    }
}

/// What both shapers must agree on in a buffer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Snapshot {
    pub state: State,
    pub info: Vec<GlyphInfo>,
    pub pos: Vec<GlyphPosition>,
}

impl From<&Buffer> for Snapshot {
    fn from(b: &Buffer) -> Self {
        Self {
            state: State {
                idx: b.idx as u32,
                max_length: b.max_length as u32,
                max_ops: b.max_ops,
                random_state: b.random_state,
                digest: b.digest,
                successful: b.successful,
                nested_too_deep: b.nested_too_deep,
                serial: b.serial,
                partial_context: b.partial_context,
                has_default_ignorables: b.has_default_ignorables,
                has_broken_syllable: b.has_broken_syllable,
                has_gpos_attachment: b.has_gpos_attachment,
            },
            info: b.info.to_vec(),
            pos: b.pos.to_vec(),
        }
    }
}

impl Snapshot {
    /// Stops with the first difference to `cxx`.
    #[track_caller]
    pub fn assert_same(&self, cxx: &Snapshot, what: impl fmt::Display) {
        assert_eq!(self.state, cxx.state, "{what}: state, Rust then C++");
        assert_eq!(self.info.len(), cxx.info.len(), "{what}: glyph count");
        for (i, (rust, cxx)) in self.info.iter().zip(&cxx.info).enumerate() {
            assert_eq!(rust, cxx, "{what}: glyph {i}, Rust then C++");
        }
        assert_eq!(self.pos.len(), cxx.pos.len(), "{what}: position count");
        for (i, (rust, cxx)) in self.pos.iter().zip(&cxx.pos).enumerate() {
            assert_eq!(rust, cxx, "{what}: position {i}, Rust then C++");
        }
    }
}

/// A C++ `Buffer`.
pub struct CxxBuffer(NonNull<CxxBufferData>);

impl Default for CxxBuffer {
    fn default() -> Self {
        Self::new()
    }
}

impl CxxBuffer {
    pub fn new() -> Self {
        Self(NonNull::new(unsafe { ot_buffer_new() }).expect("C++ buffer"))
    }
    pub fn as_ptr(&mut self) -> *mut CxxBufferData {
        self.0.as_ptr()
    }
    /// Gives the C++ buffer the contents of a Rust one.
    pub fn set(&mut self, from: &Snapshot) {
        let lists = Lists {
            info: from.info.as_ptr(),
            info_count: from.info.len(),
            pos: from.pos.as_ptr(),
            pos_count: from.pos.len(),
        };
        unsafe { ot_buffer_set(self.0.as_ptr(), &from.state, &lists) }
    }
    pub fn snapshot(&self) -> Snapshot {
        let mut state = State::default();
        let mut lists = Lists {
            info: std::ptr::null(),
            info_count: 0,
            pos: std::ptr::null(),
            pos_count: 0,
        };
        // Reading C++ glyphs as Rust ones relies on the layouts that tests/buffer.rs compares.
        unsafe {
            ot_buffer_get(self.0.as_ptr(), &mut state, &mut lists);
            Snapshot {
                state,
                info: copy(lists.info, lists.info_count),
                pos: copy(lists.pos, lists.pos_count),
            }
        }
    }
}

unsafe fn copy<T: Copy>(first: *const T, count: usize) -> Vec<T> {
    if count == 0 {
        return Vec::new();
    }
    slice::from_raw_parts(first, count).to_vec()
}

impl Drop for CxxBuffer {
    fn drop(&mut self) {
        unsafe { ot_buffer_free(self.0.as_ptr()) }
    }
}

/// A repeatable random source (splitmix64).
pub struct Rng(Cell<u64>);

impl Rng {
    pub fn new(seed: u64) -> Self {
        Self(Cell::new(seed))
    }
    pub fn next(&self) -> u64 {
        let mut z = self.0.get().wrapping_add(0x9E37_79B9_7F4A_7C15);
        self.0.set(z);
        z = (z ^ z >> 30).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ z >> 27).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ z >> 31
    }
    /// Below `n`, which must not be 0.
    pub fn below(&self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }
    pub fn one_in(&self, n: usize) -> bool {
        self.below(n) == 0
    }
    pub fn pick<T: Copy>(&self, from: &[T]) -> T {
        from[self.below(from.len())]
    }
}

pub struct Font {
    pub name: String,
    pub bytes: Vec<u8>,
}

pub fn repository() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn collect_fonts(directory: &Path, fonts: &mut Vec<Font>) {
    let mut entries: Vec<_> = fs::read_dir(directory)
        .unwrap_or_else(|e| panic!("{}: {e}", directory.display()))
        .map(|entry| entry.unwrap().path())
        .collect();
    entries.sort();
    for path in entries {
        if path.is_dir() {
            collect_fonts(&path, fonts);
        } else if path
            .extension()
            .is_some_and(|e| e == "ttf" || e == "otf" || e == "layout")
        {
            fonts.push(Font {
                name: path.file_name().unwrap().to_string_lossy().into_owned(),
                bytes: fs::read(&path).unwrap(),
            });
        }
    }
}

/// The .cpfont layout fonts of the project: four Indic ones and one with nested lookups.
pub fn layout_fonts() -> Vec<Font> {
    let mut fonts = Vec::new();
    collect_fonts(&repository().join("test/complex_shaper/data"), &mut fonts);
    assert_eq!(fonts.len(), 5);
    fonts
}

/// All fonts of the project, and those in the folder `XP_SHAPE_FONTS` if it is set.
pub fn all_fonts() -> Vec<Font> {
    let mut fonts = layout_fonts();
    collect_fonts(
        &repository().join("lib/EpdFont/builtinFonts/source"),
        &mut fonts,
    );
    assert_eq!(fonts.len(), 5 + 26);
    if let Some(directory) = env::var_os("XP_SHAPE_FONTS") {
        let before = fonts.len();
        collect_fonts(Path::new(&directory), &mut fonts);
        assert!(fonts.len() > before, "XP_SHAPE_FONTS has no fonts");
    }
    fonts
}

/// The offset and length of a table in a font file.
pub fn table_range(font: &[u8], tag: &[u8; 4]) -> Option<(usize, usize)> {
    let u32_at = |at: usize| u32::from_be_bytes(font[at..at + 4].try_into().unwrap()) as usize;
    let count = usize::from(u16::from_be_bytes([font[4], font[5]]));
    (0..count)
        .map(|i| 12 + 16 * i)
        .find(|&record| &font[record..record + 4] == tag)
        .map(|record| (u32_at(record + 8), u32_at(record + 12)))
}

/// The font without some tables: their names in the directory are changed.
pub fn without_tables(font: &[u8], tags: &[&[u8; 4]]) -> Vec<u8> {
    let mut out = font.to_vec();
    let count = usize::from(u16::from_be_bytes([font[4], font[5]]));
    for record in (0..count).map(|i| 12 + 16 * i) {
        if tags.iter().any(|tag| font[record..record + 4] == tag[..]) {
            out[record..record + 4].copy_from_slice(b"none");
        }
    }
    out
}

/// Damages a few bytes of the tables `tags`, mostly near their start and with values that
/// offsets and counts trip over.
pub fn damage(font: &mut [u8], rng: &Rng, tags: &[&[u8; 4]]) {
    for _ in 0..1 + rng.below(6) {
        let tag = rng.pick(tags);
        let Some((start, length)) = table_range(font, tag) else {
            continue;
        };
        if length < 2 {
            continue;
        }
        let reach = [16, 64, 512, usize::MAX][rng.below(4)].min(length - 1);
        let at = start + (rng.below(reach) & !1);
        let random = rng.next() as u16;
        let value = rng.pick(&[
            0,
            1,
            2,
            3,
            4,
            5,
            8,
            0x7FFF,
            0x8000,
            0xFFFF,
            random,
            random % 512,
        ]);
        if let Some(bytes) = font.get_mut(at..at + 2) {
            bytes.copy_from_slice(&value.to_be_bytes());
        }
    }
}

/// A field of a table that `pack` lays out.
#[derive(Clone, Copy)]
pub enum Field {
    U16(u16),
    U32(u32),
    /// The 16-bit or 32-bit offset of a subtable, by its index.
    Offset16(usize),
    Offset32(usize),
}

/// A table: its fields, then its subtables. Offsets past 64 KB are cut to 16 bits.
pub fn pack(fields: &[Field], subtables: &[Vec<u8>]) -> Vec<u8> {
    let size = |field: &Field| match field {
        Field::U16(_) | Field::Offset16(_) => 2,
        Field::U32(_) | Field::Offset32(_) => 4,
    };
    let mut at: usize = fields.iter().map(size).sum();
    let offsets: Vec<_> = subtables
        .iter()
        .map(|subtable| {
            at += subtable.len();
            at - subtable.len()
        })
        .collect();
    let mut out = Vec::with_capacity(at);
    for field in fields {
        match *field {
            Field::U16(v) => out.extend(v.to_be_bytes()),
            Field::U32(v) => out.extend(v.to_be_bytes()),
            Field::Offset16(i) => out.extend((offsets[i] as u16).to_be_bytes()),
            Field::Offset32(i) => out.extend((offsets[i] as u32).to_be_bytes()),
        }
    }
    out.extend(subtables.concat());
    out
}

/// A table of big-endian u16 values.
pub fn words(values: &[u16]) -> Vec<u8> {
    values.iter().flat_map(|v| v.to_be_bytes()).collect()
}

/// A font file with these tables.
pub fn sfnt(tables: &[(&[u8; 4], Vec<u8>)]) -> Vec<u8> {
    let mut out = vec![0, 1, 0, 0];
    out.extend(words(&[tables.len() as u16, 0, 0, 0]));
    let mut at = 12 + 16 * tables.len();
    for (tag, bytes) in tables {
        out.extend(*tag);
        for value in [0, at as u32, bytes.len() as u32] {
            out.extend(value.to_be_bytes());
        }
        at += bytes.len().next_multiple_of(4);
    }
    for (_, bytes) in tables {
        out.extend(bytes);
        out.resize(out.len().next_multiple_of(4), 0);
    }
    out
}

/// `head` and `maxp` for a font of `glyphs` glyphs.
pub fn head_and_maxp(upem: u16, glyphs: u16) -> [(&'static [u8; 4], Vec<u8>); 2] {
    let mut head = vec![0; 54];
    head[18..20].copy_from_slice(&upem.to_be_bytes());
    let mut maxp = vec![0; 6];
    maxp[4..6].copy_from_slice(&glyphs.to_be_bytes());
    [(b"head", head), (b"maxp", maxp)]
}

#[repr(C)]
pub struct CxxPlanData {
    _opaque: [u8; 0],
}

#[repr(C)]
#[derive(Debug, Default, PartialEq)]
struct PlanValues {
    chosen_script: u32,
    global_mask: u32,
    indic_masks: [u32; 7],
    use_rphf_mask: u32,
    use_topographical_masks: [u32; 4],
    would: [[u16; 2]; 5],
    would_stage: [u8; 5],
    script: u8,
    shaper: u8,
    indic_config: i8,
    apply_gpos: bool,
    fallback_glyph_classes: bool,
    zero_marks: bool,
    adjust_mark_positioning_when_zeroing: bool,
    is_old_spec: bool,
    zero_context: bool,
}

#[repr(C)]
struct PlanLists {
    lookups: *const PlannedLookup,
    lookup_count: usize,
    stages: *const Stage,
    stage_count: usize,
}

#[repr(C)]
struct CxxSettings {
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
    fn ot_plan_new() -> *mut CxxPlanData;
    fn ot_plan_free(plan: *mut CxxPlanData);
    fn ot_plan_build(
        plan: *mut CxxPlanData,
        face: *const CxxFaceData,
        script: u8,
        languages: *const u32,
    ) -> bool;
    fn ot_plan_load(
        plan: *mut CxxPlanData,
        face: *const CxxFaceData,
        script: u8,
        languages: *const u32,
    ) -> bool;
    fn ot_plan_values(plan: *const CxxPlanData, out: *mut PlanValues);
    fn ot_plan_lists(plan: *const CxxPlanData, table: i32, out: *mut PlanLists);
    fn ot_plan_settings(plan: *const CxxPlanData, table: i32, i: usize, out: *mut CxxSettings);
    fn ot_plan_heap_bytes(plan: *const CxxPlanData) -> usize;
    fn ot_language_tags(i: usize) -> *const u32;
}

pub const SCRIPTS: [Script; 10] = [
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

/// Every language setting the shaper knows, and none: zero-terminated language system tags.
pub fn languages() -> Vec<[u32; 4]> {
    let mut all = vec![[0; 4]];
    for i in 0.. {
        let tags = unsafe { ot_language_tags(i) };
        if tags.is_null() {
            break;
        }
        // Three tags at most, the last of which may be missing its terminator.
        let mut language = [0; 4];
        for (at, tag) in language.iter_mut().take(3).enumerate() {
            *tag = unsafe { *tags.add(at) };
            if *tag == 0 {
                break;
            }
        }
        all.push(language);
    }
    assert!(all.len() > 40);
    all
}

/// A C++ `Plan`.
pub struct CxxPlan(NonNull<CxxPlanData>);

impl Default for CxxPlan {
    fn default() -> Self {
        Self::new()
    }
}

impl CxxPlan {
    pub fn new() -> Self {
        Self(NonNull::new(unsafe { ot_plan_new() }).expect("C++ plan"))
    }
    pub fn as_ptr(&self) -> *const CxxPlanData {
        self.0.as_ptr()
    }
    /// `languages` ends with a zero.
    pub fn build(&mut self, face: &CxxFace, script: Script, languages: &[u32; 4]) -> bool {
        unsafe {
            ot_plan_build(
                self.0.as_ptr(),
                face.as_ptr(),
                script as u8,
                languages.as_ptr(),
            )
        }
    }
    pub fn load(&mut self, face: &CxxFace, script: Script, languages: &[u32; 4]) -> bool {
        unsafe {
            ot_plan_load(
                self.0.as_ptr(),
                face.as_ptr(),
                script as u8,
                languages.as_ptr(),
            )
        }
    }
    /// Heap the plan holds.
    pub fn heap_bytes(&self) -> usize {
        unsafe { ot_plan_heap_bytes(self.0.as_ptr()) }
    }
}

impl Drop for CxxPlan {
    fn drop(&mut self) {
        unsafe { ot_plan_free(self.0.as_ptr()) }
    }
}

/// Compares every field of two plans, and the settings and filters of each planned lookup.
#[track_caller]
pub fn assert_same_plan(rust: &Plan, face: &Face, cxx: &CxxPlan, what: impl fmt::Display) {
    use WouldFeature::{Blwf, Pref, Pstf, Rphf, Vatu};
    let values = PlanValues {
        chosen_script: rust.chosen_script,
        global_mask: rust.global_mask,
        indic_masks: {
            let m = &rust.indic_masks;
            [m.rphf, m.pref, m.blwf, m.abvf, m.half, m.pstf, m.init]
        },
        use_rphf_mask: rust.use_rphf_mask,
        use_topographical_masks: rust.use_topographical_masks,
        would: [Rphf, Pref, Blwf, Pstf, Vatu].map(|feature| {
            let lookups = rust.would_lookups(feature);
            [lookups.start as u16, lookups.end as u16]
        }),
        would_stage: rust.would_stage,
        script: rust.script as u8,
        shaper: rust.shaper as u8,
        indic_config: rust.indic_config.map_or(-1, |config| {
            INDIC_CONFIGS.iter().position(|c| c == config).unwrap() as i8
        }),
        apply_gpos: rust.apply_gpos,
        fallback_glyph_classes: rust.fallback_glyph_classes,
        zero_marks: rust.zero_marks,
        adjust_mark_positioning_when_zeroing: rust.adjust_mark_positioning_when_zeroing,
        is_old_spec: rust.is_old_spec,
        zero_context: rust.zero_context(),
    };
    let mut cxx_values = PlanValues::default();
    unsafe { ot_plan_values(cxx.as_ptr(), &mut cxx_values) }
    assert_eq!(values, cxx_values, "{what}: Rust then C++");
    for table in LAYOUT_TABLES {
        let mut lists = PlanLists {
            lookups: std::ptr::null(),
            lookup_count: 0,
            stages: std::ptr::null(),
            stage_count: 0,
        };
        let (lookups, stages) = unsafe {
            ot_plan_lists(cxx.as_ptr(), table as i32, &mut lists);
            (
                copy(lists.lookups, lists.lookup_count),
                copy(lists.stages, lists.stage_count),
            )
        };
        assert_eq!(rust.lookups[table][..], lookups, "{what}: {table:?}");
        assert_eq!(rust.stages[table][..], stages, "{what}: {table:?}");
        for (i, lookup) in lookups.iter().enumerate() {
            let settings = rust.settings(face, table, i);
            let mut c = CxxSettings {
                digest: Digest::default(),
                subtable_digests: std::ptr::null(),
                mask: 0,
                has_digest: false,
                auto_zwnj: false,
                auto_zwj: false,
                random: false,
                per_syllable: false,
            };
            unsafe { ot_plan_settings(cxx.as_ptr(), table as i32, i, &mut c) }
            assert_eq!(
                (
                    settings.digest,
                    settings.mask,
                    settings.auto_zwnj,
                    settings.auto_zwj,
                    settings.random,
                    settings.per_syllable
                ),
                (
                    c.has_digest.then_some(c.digest),
                    c.mask,
                    c.auto_zwnj,
                    c.auto_zwj,
                    c.random,
                    c.per_syllable
                ),
                "{what}: {table:?} settings {i}"
            );
            let subtables = subtable_count(face.lookup(table, lookup.index.into()));
            let bytes = usize::from(subtables) * DIGEST_BYTES;
            assert_eq!(settings.subtable_digests.is_some(), c.has_digest);
            if c.has_digest {
                let cxx = unsafe { copy(c.subtable_digests, bytes) };
                let rust = settings.subtable_digests.unwrap().get(..bytes);
                assert_eq!(rust, Some(&cxx[..]), "{what}: {table:?} filters {i}");
            }
        }
    }
}

const TAGS: [&[u8; 4]; 32] = [
    b"rvrn", b"frac", b"rand", b"abvm", b"blwm", b"ccmp", b"locl", b"mark", b"mkmk", b"rlig",
    b"calt", b"clig", b"dist", b"kern", b"liga", b"nukt", b"akhn", b"rphf", b"rkrf", b"pref",
    b"blwf", b"abvf", b"half", b"pstf", b"vatu", b"cjct", b"init", b"pres", b"haln", b"isol",
    b"fina", b"zzzz",
];

/// Records of tags and 16-bit offsets, as a script, language or feature list has.
fn record_list(
    rng: &Rng,
    before: &[Field],
    mut tags: Vec<[u8; 4]>,
    tables: Vec<Vec<u8>>,
) -> Vec<u8> {
    // Sorted as in a good font, or not.
    if !rng.one_in(8) {
        tags.sort();
    }
    let mut fields = before.to_vec();
    fields.push(Field::U16(tags.len() as u16));
    for (i, tag) in tags.iter().enumerate() {
        fields.push(Field::U32(u32::from_be_bytes(*tag)));
        fields.push(Field::Offset16(i));
    }
    // Subtables that `before` points to come after those of the records.
    pack(&fields, &tables)
}

fn random_coverage(rng: &Rng) -> Vec<u8> {
    let mut glyphs: Vec<u16> = (0..rng.below(8)).map(|_| rng.below(500) as u16).collect();
    glyphs.sort();
    let format = 1 + rng.below(2) as u16;
    let records = if format == 1 {
        glyphs.len()
    } else {
        glyphs.len() / 3
    };
    let mut out = vec![format, records as u16];
    out.extend(glyphs);
    words(&out)
}

fn random_subtable(rng: &Rng, extension: bool) -> Vec<u8> {
    if extension {
        let kind = rng.pick(&[1, 4, 5, 6, 6, 6, 6, 7, 8, 9]);
        return pack(
            &[
                Field::U16(rng.pick(&[1, 1, 1, 1, 1, 1, 1, 2])),
                Field::U16(kind),
                Field::Offset32(0),
            ],
            &[random_subtable(rng, false)],
        );
    }
    // Good enough for every format: the filters read a coverage at 2, 6 or after a backtrack.
    let backtrack = rng.below(3);
    let mut fields = vec![
        Field::U16(1 + rng.below(3) as u16),
        rng.pick(&[Field::Offset16(0), Field::U16(backtrack as u16)]),
    ];
    fields.extend((0..backtrack + 4).map(|_| Field::Offset16(rng.below(3))));
    pack(
        &fields,
        &[
            random_coverage(rng),
            random_coverage(rng),
            random_coverage(rng),
        ],
    )
}

fn random_condition(rng: &Rng, depth: usize) -> Vec<u8> {
    let small = || rng.pick(&[0u16, 1, 0xFFFF, 0x4000, 0xC000]);
    // Offsets of 24 bits are written as bytes.
    let nested = |head: &[u8], count: usize| {
        let mut out = head.to_vec();
        let mut parts = Vec::new();
        for _ in 0..count {
            let at = head.len() + 3 * count + parts.len();
            out.extend(&(at as u32).to_be_bytes()[1..]);
            parts.extend(random_condition(rng, depth + 1));
        }
        out.extend(parts);
        out
    };
    let kind = if depth > 10 {
        1
    } else {
        rng.pick(&[1u8, 1, 2, 3, 4, 5, 5, 6])
    };
    match kind {
        1 => words(&[1, 0, small(), small()]),
        2 => words(&[2, small(), 0, 0]),
        3 | 4 => {
            let count = rng.below(4);
            nested(&[0, kind, count as u8], count)
        }
        5 => nested(&[0, 5], 1),
        _ => words(&[6, 0]),
    }
}

/// A GSUB or GPOS table with made-up scripts, languages, features, feature variations and
/// lookups. The lookups have coverage tables, but do nothing useful.
pub fn random_layout(rng: &Rng) -> Vec<u8> {
    let feature_count = rng.below(TAGS.len());
    let lookup_count = rng.below(14);
    let index = |count: usize| rng.below(count + usize::from(rng.one_in(6)) + 1) as u16;
    let feature = |rng: &Rng| {
        let count = if rng.one_in(3_000) {
            4_000
        } else {
            rng.below(5)
        };
        let mut out = vec![0, count as u16];
        out.extend((0..count).map(|_| index(lookup_count)));
        words(&out)
    };
    let lang_sys = |rng: &Rng| {
        let required = if rng.one_in(3) {
            index(feature_count)
        } else {
            0xFFFF
        };
        let count = rng.below(2 * feature_count + 1);
        let mut out = vec![0, required, count as u16];
        out.extend((0..count).map(|_| index(feature_count)));
        words(&out)
    };
    let languages: [&[u8; 4]; 8] = [
        b"dflt", b"MAR ", b"HIN ", b"BEN ", b"MAL ", b"MLR ", b"DHV ", b"SNH ",
    ];
    let scripts: [&[u8; 4]; 14] = [
        b"DFLT", b"dflt", b"latn", b"dev3", b"dev2", b"deva", b"bng2", b"beng", b"mlm2", b"mlym",
        b"tel2", b"telu", b"sinh", b"knd3",
    ];
    let some = |from: &[&[u8; 4]], keep: usize| -> Vec<[u8; 4]> {
        from.iter()
            .filter(|_| rng.below(4) < keep)
            .map(|tag| **tag)
            .collect()
    };
    let script_tags = some(&scripts, 1 + rng.below(3));
    let script_tables = script_tags
        .iter()
        .map(|_| {
            let tags = some(&languages, 1);
            let mut tables: Vec<_> = tags.iter().map(|_| lang_sys(rng)).collect();
            tables.push(lang_sys(rng));
            let default = if rng.one_in(5) {
                Field::U16(0)
            } else {
                Field::Offset16(tags.len())
            };
            record_list(rng, &[default], tags, tables)
        })
        .collect();
    let script_list = record_list(rng, &[], script_tags, script_tables);
    let feature_tags = (0..feature_count).map(|_| *rng.pick(&TAGS)).collect();
    let features = (0..feature_count).map(|_| feature(rng)).collect();
    let feature_list = record_list(rng, &[], feature_tags, features);

    let lookups: Vec<_> = (0..lookup_count)
        .map(|_| {
            let kind = 1 + rng.below(9) as u16;
            let count = rng.below(4);
            let mut fields = vec![
                Field::U16(kind),
                Field::U16(rng.pick(&[0, 8, 0x10, 0x100])),
                Field::U16(count as u16),
            ];
            fields.extend((0..count).map(Field::Offset16));
            fields.push(Field::U16(rng.below(3) as u16));
            let subtables: Vec<_> = (0..count)
                .map(|_| random_subtable(rng, (7..=9).contains(&kind) && !rng.one_in(8)))
                .collect();
            pack(&fields, &subtables)
        })
        .collect();
    let mut fields = vec![Field::U16(lookup_count as u16)];
    fields.extend((0..lookup_count).map(Field::Offset16));
    let lookup_list = pack(&fields, &lookups);

    let with_variations = rng.one_in(2);
    let mut fields = vec![
        Field::U16(if rng.one_in(40) { 2 } else { 1 }),
        Field::U16(with_variations.into()),
        Field::Offset16(0),
        Field::Offset16(1),
        Field::Offset16(2),
    ];
    let mut tables = vec![script_list, feature_list, lookup_list];
    if with_variations {
        fields.push(Field::Offset32(3));
        let count = rng.below(4);
        let mut records = vec![Field::U32(0x10000), Field::U32(count as u32)];
        records.extend((0..2 * count).map(Field::Offset32));
        let sets: Vec<_> = (0..count)
            .flat_map(|_| {
                let conditions: Vec<_> = (0..rng.below(3))
                    .map(|_| random_condition(rng, 0))
                    .collect();
                let mut set = vec![Field::U16(conditions.len() as u16)];
                set.extend((0..conditions.len()).map(Field::Offset32));
                let count = rng.below(4);
                let mut substitution = vec![Field::U16(1), Field::U16(0), Field::U16(count as u16)];
                for i in 0..count {
                    substitution.extend([Field::U16(index(feature_count)), Field::Offset32(i)]);
                }
                let features: Vec<_> = (0..count).map(|_| feature(rng)).collect();
                [pack(&set, &conditions), pack(&substitution, &features)]
            })
            .collect();
        tables.push(pack(&records, &sets));
    }
    pack(&fields, &tables)
}
