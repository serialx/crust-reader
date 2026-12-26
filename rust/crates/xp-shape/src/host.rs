#![allow(unsafe_code)]
//! What the shaping service needs from the device around it.

use core::ffi::CStr;

/// Sizes that depend on the board's memory.
#[derive(Clone, Copy, Debug)]
pub struct Limits {
    /// Most bytes that tables, faces and shaped runs may take together.
    pub budget: usize,
    /// Free heap left to the section build and the page render. It is counted against the
    /// total, not the largest block: shaping allocates at most a few KB at a time.
    pub reserve: usize,
    /// The largest layout font that may be read into the heap.
    pub heap_source: usize,
    /// Faces in memory at the same time, at most `MAX_FACES`. A new one more drops them all.
    pub faces: usize,
    /// Below this much free heap a text keeps no shaper, and a scope only one.
    pub keep_free: usize,
    /// The shaped-run cache: slots (a power of two) and bytes of text.
    pub cache_slots: usize,
    pub cache_bytes: usize,
    /// The layout memo: most entries and bytes of text.
    pub memo_entries: usize,
    pub memo_bytes: usize,
}

pub const MAX_FACES: usize = 8;

impl Limits {
    /// Boards without PSRAM. An Indic font's 5-80 KB of layout tables are mapped from flash;
    /// only small ones (Tamil, Gurmukhi, Malayalam: 7-16 KB) may sit in the heap.
    pub const INTERNAL: Self = Self {
        budget: 64 * 1024,
        reserve: 20 * 1024,
        heap_source: 16 * 1024,
        faces: 2, // regular and bold without a new face at every style change
        keep_free: 48 * 1024,
        cache_slots: 128,
        cache_bytes: 4 * 1024,
        memo_entries: 384,
        memo_bytes: 16 * 1024,
    };
    pub const PSRAM: Self = Self {
        budget: 1024 * 1024,
        reserve: 0,
        heap_source: usize::MAX, // the budget alone bounds it
        faces: MAX_FACES,
        keep_free: 0,
        cache_slots: 256,
        cache_bytes: 32 * 1024,
        memo_entries: 2048,
        memo_bytes: 128 * 1024,
    };
}

/// A log line of the service.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Event {
    FaceReady {
        scale: u32,
        glyphs: u32,
        users: u32,
        in_use: usize,
    },
    /// The tables were read, but they are malformed.
    Unusable,
    Refused {
        bytes: usize,
        in_use: usize,
        budget: usize,
        free: usize,
        largest: usize,
    },
    /// Lookups nest deeper than `MAX_NESTING_LEVEL`. One line per font.
    TooDeep,
    /// The table fits neither the heap nor a flash copy. One line per table.
    TooLarge { bytes: u32 },
}

/// An open font file.
pub trait FontFile {
    fn size(&self) -> u32;
    /// Fills `bytes` from `offset`; false when the file ends before or cannot be read.
    fn read_at(&mut self, offset: u32, bytes: &mut [u8]) -> bool;
}

/// The device. All functions are called with the shaping lock held.
///
/// # Safety
/// `allocate` returns null or a block of the size, aligned for `usize`, that is live until
/// `free`. `map` returns null or `length` bytes that do not change until `unmap`.
pub unsafe trait Host {
    const LIMITS: Limits;
    /// Whether `Shaping::shape_file` is used. Without it the code that plans a font from its own
    /// tables is not linked.
    const FONT_FILES: bool;
    type File<'a>: FontFile;

    /// Memory for tables and shaped runs: PSRAM first where there is some.
    fn allocate(bytes: usize) -> *mut u8;
    /// # Safety
    /// `block` came from `allocate` and is not used afterwards.
    unsafe fn free(block: *mut u8);
    fn free_heap() -> usize;
    fn largest_block() -> usize;
    fn millis() -> u32;
    fn log(event: Event);

    /// Runs `read` on the opened card font. `None` when it does not open.
    fn with_file<T>(path: &CStr, read: impl FnOnce(&mut Self::File<'_>) -> T) -> Option<T>;

    /// Whether `map` could ever succeed for this table. When true, a failed `map` may succeed
    /// later.
    fn can_map(key: u32, length: u32) -> bool;
    /// The table at `offset` of the file, mapped from its copy in flash, which is made first
    /// where it is missing. Null when that fails.
    fn map(path: &CStr, offset: u32, key: u32, length: u32) -> *const u8;
    /// # Safety
    /// `data` came from `map` and is not used afterwards.
    unsafe fn unmap(data: *const u8);
}
