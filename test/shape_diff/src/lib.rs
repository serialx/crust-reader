//! Links the C++ reference shaper (`lib/OtShaper`) into Rust tests of `xp-shape`.
//!
//! Each unit adds its own `bridge/<name>.cpp` with C functions around the reference, declares
//! them in its own `tests/<name>.rs`, and shares what is here: fonts, faces, buffers and a
//! repeatable random source.

use std::{
    env, fmt, fs,
    marker::PhantomData,
    path::{Path, PathBuf},
    ptr::NonNull,
    slice,
};
use xp_shape::{
    buffer::{Buffer, GlyphInfo, GlyphPosition},
    digest::Digest,
    heap::HeapCheck,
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
pub struct Rng(pub u64);

impl Rng {
    pub fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ z >> 30).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ z >> 27).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ z >> 31
    }
    /// Below `n`, which must not be 0.
    pub fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }
    pub fn one_in(&mut self, n: usize) -> bool {
        self.below(n) == 0
    }
    pub fn pick<T: Copy>(&mut self, from: &[T]) -> T {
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
pub fn damage(font: &mut [u8], rng: &mut Rng, tags: &[&[u8; 4]]) {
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
