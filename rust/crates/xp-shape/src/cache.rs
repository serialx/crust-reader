#![allow(unsafe_code)]
//! Shaped runs that are kept: the cache and the layout memo.
//!
//! Layout measures every word and the page render draws it again, and common words recur
//! through a chapter. The cache is a small direct-mapped table over one fixed arena, which is
//! simply reset when it is full.
//!
//! The memo never evicts. Between `Shaping::begin_memo` and `end_memo` it keeps every run and
//! also every text that failed to shape, so a paragraph that is measured in one pass and laid
//! out in the next comes out the same both times.

use crate::{
    host::Host,
    memory::Memory,
    text::{append, Bytes},
};
use core::{mem::size_of, ptr, slice};

/// Whose run it is and how it was shaped.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct RunKey {
    /// `Shaper::id`, which is never 0.
    pub owner: u32,
    pub scale: u32,
    /// `hash` of the text.
    pub hash: u32,
}

#[derive(Clone, Copy)]
#[repr(C)]
struct Entry {
    key: RunKey,
    /// Where the arena holds the text, and after it the shaped run.
    offset: u32,
    text: u16,
    shaped: u16,
}

/// 32-bit FNV-1a. A shaping table's key in a .cpfont file is computed the same way.
pub fn hash(bytes: &[u8]) -> u32 {
    bytes.iter().fold(2_166_136_261, |hash, &byte| {
        (hash ^ u32::from(byte)).wrapping_mul(16_777_619)
    })
}

/// Entries over an arena of bytes, both in budgeted memory.
struct Store {
    entries: *mut Entry,
    arena: *mut u8,
    /// Elements of the two blocks.
    entry_capacity: usize,
    arena_capacity: usize,
    /// Bytes used.
    head: usize,
}

impl Store {
    const fn new() -> Self {
        Self {
            entries: ptr::null_mut(),
            arena: ptr::null_mut(),
            entry_capacity: 0,
            arena_capacity: 0,
            head: 0,
        }
    }

    /// The first `count` entries, which were written.
    fn entries(&self, count: usize) -> &[Entry] {
        if self.entries.is_null() {
            return &[];
        }
        // SAFETY: the block holds `entry_capacity` entries, and it is freed with `self.entries`
        // set to null.
        unsafe { slice::from_raw_parts(self.entries, count.min(self.entry_capacity)) }
    }

    fn write_entry(&mut self, at: usize, entry: Entry) {
        if at < self.entry_capacity {
            // SAFETY: inside the block.
            unsafe { self.entries.add(at).write(entry) };
        }
    }

    /// The bytes written so far.
    fn bytes(&self) -> &[u8] {
        if self.arena.is_null() {
            return &[];
        }
        // SAFETY: `head` bytes of the block were written, and it is freed as above.
        unsafe { slice::from_raw_parts(self.arena, self.head) }
    }

    /// The shaped run of `entry` when it is this text shaped the same way.
    fn shaped(&self, entry: &Entry, key: RunKey, text: &[u8]) -> Option<&[u8]> {
        if entry.key != key || usize::from(entry.text) != text.len() {
            return None;
        }
        let kept = self.bytes().get(entry.offset as usize..)?;
        let (known, rest) = kept.split_at_checked(text.len())?;
        (known == text).then(|| rest.get(..usize::from(entry.shaped)))?
    }

    /// Writes the text and its shaped run behind the others.
    fn add(&mut self, key: RunKey, text: &[u8], shaped: &[u8]) -> Option<Entry> {
        let entry = Entry {
            key,
            offset: self.head as u32,
            text: u16::try_from(text.len()).ok()?,
            shaped: u16::try_from(shaped.len()).ok()?,
        };
        if self.arena_capacity - self.head < text.len() + shaped.len() {
            return None;
        }
        for part in [text, shaped] {
            // SAFETY: there is room for both parts, and neither lies in the arena, which only
            // lends its bytes while `self` is borrowed.
            unsafe {
                ptr::copy_nonoverlapping(part.as_ptr(), self.arena.add(self.head), part.len())
            };
            self.head += part.len();
        }
        Some(entry)
    }

    fn free<H: Host>(&mut self, memory: &mut Memory<H>) {
        let old = core::mem::replace(self, Self::new());
        // SAFETY: both blocks came from `memory`, or are null, and nothing points to them now.
        unsafe {
            memory.free(old.entries.cast());
            memory.free(old.arena);
        }
    }
}

/// The cache keeps no run that takes more than this part of its arena.
const LARGEST_PART: usize = 8;

pub struct Cache(Store);

impl Cache {
    pub const fn new() -> Self {
        Self(Store::new())
    }

    fn slot(&self, key: RunKey) -> usize {
        key.hash as usize & self.0.entry_capacity.wrapping_sub(1)
    }

    pub fn find(&self, key: RunKey, text: &[u8]) -> Option<&[u8]> {
        let entry = self.0.entries(self.0.entry_capacity).get(self.slot(key))?;
        self.0.shaped(entry, key, text)
    }

    pub fn store<H: Host>(
        &mut self,
        memory: &mut Memory<H>,
        key: RunKey,
        text: &[u8],
        shaped: &[u8],
    ) {
        let bytes = text.len() + shaped.len();
        let limits = &H::LIMITS;
        if bytes > limits.cache_bytes / LARGEST_PART || !self.prepare(memory) {
            return;
        }
        if self.0.arena_capacity - self.0.head < bytes {
            self.forget();
        }
        if let Some(entry) = self.0.add(key, text, shaped) {
            self.0.write_entry(self.slot(key), entry);
        }
    }

    fn prepare<H: Host>(&mut self, memory: &mut Memory<H>) -> bool {
        if !self.0.entries.is_null() {
            return true;
        }
        let limits = &H::LIMITS;
        self.0.entries = memory
            .allocate(limits.cache_slots * size_of::<Entry>())
            .cast();
        self.0.arena = memory.allocate(limits.cache_bytes);
        if self.0.entries.is_null() || self.0.arena.is_null() {
            self.0.free(memory);
            return false;
        }
        self.0.entry_capacity = limits.cache_slots;
        self.0.arena_capacity = limits.cache_bytes;
        self.forget();
        true
    }

    /// Drops every run and keeps the memory.
    pub fn forget(&mut self) {
        self.0.head = 0;
        if !self.0.entries.is_null() {
            // SAFETY: the block holds this many entries, and all zeros is an entry that belongs
            // to no shaper.
            unsafe { ptr::write_bytes(self.0.entries, 0, self.0.entry_capacity) };
        }
    }

    pub fn free<H: Host>(&mut self, memory: &mut Memory<H>) {
        self.0.free(memory);
    }
}

pub struct Memo {
    store: Store,
    count: usize,
    /// Open `begin_memo` calls.
    pub depth: u16,
}

impl Memo {
    pub const fn new() -> Self {
        Self {
            store: Store::new(),
            count: 0,
            depth: 0,
        }
    }

    /// The shaped run, or an empty one for a text that failed to shape.
    pub fn find(&self, key: RunKey, text: &[u8], failed: bool) -> Option<&[u8]> {
        let mut entries = self.store.entries(self.count).iter();
        entries.find_map(|entry| {
            if (entry.shaped == 0) != failed {
                return None;
            }
            self.store.shaped(entry, key, text)
        })
    }

    pub fn store<H: Host>(
        &mut self,
        memory: &mut Memory<H>,
        key: RunKey,
        text: &[u8],
        shaped: &[u8],
    ) {
        let limits = &H::LIMITS;
        let longest = usize::from(u16::MAX);
        if self.depth == 0 || text.len() > longest || shaped.len() > longest {
            return;
        }
        let bytes = self.store.head + text.len() + shaped.len();
        if self.count >= limits.memo_entries || bytes > limits.memo_bytes {
            return;
        }
        if self.count == self.store.entry_capacity {
            let capacity = (self.count * 2).max(64);
            let used = self.count * size_of::<Entry>();
            let size = capacity * size_of::<Entry>();
            let Some(block) = grow(memory, self.store.entries.cast(), used, size) else {
                return;
            };
            self.store.entries = block.cast();
            self.store.entry_capacity = capacity;
        }
        if bytes > self.store.arena_capacity {
            let mut capacity = (self.store.arena_capacity * 2).max(2048);
            while capacity < bytes {
                capacity *= 2; // `bytes` is at most `memo_bytes`
            }
            let capacity = capacity.min(limits.memo_bytes);
            let Some(block) = grow(memory, self.store.arena, self.store.head, capacity) else {
                return;
            };
            self.store.arena = block;
            self.store.arena_capacity = capacity;
        }
        if let Some(entry) = self.store.add(key, text, shaped) {
            self.store.write_entry(self.count, entry);
            self.count += 1;
        }
    }

    /// Drops every run and keeps the memory.
    pub fn forget(&mut self) {
        self.count = 0;
        self.store.head = 0;
    }

    pub fn free<H: Host>(&mut self, memory: &mut Memory<H>) {
        self.count = 0;
        self.store.free(memory);
    }
}

/// A block of `size` bytes in place of `old`, which keeps its first `used` bytes and stays when
/// there is no memory.
fn grow<H: Host>(
    memory: &mut Memory<H>,
    old: *mut u8,
    used: usize,
    size: usize,
) -> Option<*mut u8> {
    let block = memory.allocate(size);
    if block.is_null() {
        return None;
    }
    if !old.is_null() {
        // SAFETY: `old` holds `used` bytes, the new block is larger, and `old` came from
        // `memory`; its only pointer is replaced by the caller.
        unsafe {
            ptr::copy_nonoverlapping(old, block, used);
            memory.free(old);
        }
    }
    Some(block)
}

/// Appends a kept run to `out`; `None` when the run is not known.
pub fn append_known(kept: Option<&[u8]>, out: &mut Bytes) -> Option<bool> {
    kept.map(|run| append(out, run))
}

impl Default for Cache {
    fn default() -> Self {
        Self::new()
    }
}

impl Default for Memo {
    fn default() -> Self {
        Self::new()
    }
}
