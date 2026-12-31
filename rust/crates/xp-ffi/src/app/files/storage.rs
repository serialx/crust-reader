#![forbid(unsafe_code)]
use super::{Box, Text, Vec};
use crate::app::{home_books, image_path, stable_owner::StableOwner};
use core::ffi::CStr;

mod order;

pub const LIMIT: usize = 500;
pub type Scratch = [u8; LIMIT];

pub fn scratch() -> Option<Box<Scratch>> {
    crate::app::stable_owner::initialized(|| [0; LIMIT])
}

/// An open HAL handle. Drop closes it under the storage mutex.
pub trait File: Sized {
    type Entry<'dir>: Entry
    where
        Self: 'dir;
    fn directory(&self) -> bool;
    fn rewind(&mut self);
    fn position(&self) -> usize;
    fn next(&mut self) -> Option<Self::Entry<'_>>;
    fn read_error(&self) -> bool;
    fn seek(&mut self, cursor: usize) -> bool;
}

pub trait Entry {
    fn directory(&self) -> bool;
    fn name(&self, buffer: &mut Scratch) -> usize;
}

pub trait Storage {
    type Handle: File;
    fn open(&self, path: &CStr) -> Option<Self::Handle>;
    fn show_hidden(&self) -> bool;
    fn less(&self, a: &CStr, b: &CStr) -> bool;
    fn exists(&self, path: &CStr) -> bool;
    fn cache_path(&self, path: &[u8]) -> Option<Text>;
    fn remove(&self, path: &CStr) -> bool;
    fn remove_tree(&self, path: &CStr) -> bool;
    fn rmdir(&self, path: &CStr) -> bool;
    fn sleep_image_changed(&self, path: &[u8]);
    fn move_book(&self, old: &[u8], new: &[u8]) -> bool {
        super::clippings_facade::storage(|s| s.move_book_with_state(old, new)).unwrap_or(false)
    }
    fn delete_clippings(&self, path: &[u8]) -> bool {
        super::clippings_facade::storage(|s| s.delete_for_path(path, b"epub")).unwrap_or(false)
    }
}

const CHUNK_BYTES: usize = 1024;

struct Chunk {
    data: [u8; CHUNK_BYTES],
    used: usize,
    next: Option<Box<Chunk>>,
}

impl Drop for Chunk {
    fn drop(&mut self) {
        while let Some(mut next) = self.next.take() {
            self.next = next.next.take();
        }
    }
}

// Each permutation entry stays one word. Files uses byte offsets in the
// sealed chain (including unused chunk tails), Viewer uses indices in Text.
#[derive(Clone, Copy)]
pub(in crate::app) struct Name(usize);

impl Name {
    pub(in crate::app) fn text(self, texts: &[Text]) -> Option<&CStr> {
        Some(texts.get(self.0)?.card_name())
    }

    fn in_chain(self, first: Option<&Chunk>) -> Option<&CStr> {
        let mut offset = self.0;
        let mut chunk = first?;
        while offset >= CHUNK_BYTES {
            offset -= CHUNK_BYTES;
            chunk = chunk.next.as_deref()?;
        }
        CStr::from_bytes_until_nul(chunk.data.get(offset..chunk.used)?).ok()
    }
}

const INDEX_SLOTS: usize = 16;

// Only sorting needs repeated random access. Each slot starts a power-of-two
// group of chunks, so a lookup follows at most group size minus one links.
struct ChunkIndex<'a> {
    starts: [Option<&'a Chunk>; INDEX_SLOTS],
    shift: u32,
}

impl<'a> ChunkIndex<'a> {
    fn new(mut next: Option<&'a Chunk>, bytes: usize) -> Self {
        let mut starts = [None; INDEX_SLOTS];
        let mut shift = CHUNK_BYTES.trailing_zeros();
        while bytes.div_ceil(starts.len()) > 1 << shift {
            shift += 1;
        }
        let mut base = 0;
        while let Some(chunk) = next {
            if base & ((1 << shift) - 1) == 0 {
                starts[base >> shift] = Some(chunk);
            }
            base += CHUNK_BYTES;
            next = chunk.next.as_deref();
        }
        Self { starts, shift }
    }

    fn get(&self, name: Name) -> Option<&'a CStr> {
        let first = *self.starts.get(name.0 >> self.shift)?;
        Name(name.0 & ((1 << self.shift) - 1)).in_chain(first)
    }
}

enum Names<'a> {
    Files(&'a ChunkIndex<'a>),
    Viewer(&'a [Text]),
}

impl<'a> Names<'a> {
    fn get(&self, name: Name) -> Option<&'a CStr> {
        match self {
            Self::Viewer(texts) => name.text(texts),
            Self::Files(index) => index.get(name),
        }
    }
}

// Keep the table off the directory traversal and render frames.
#[inline(never)]
fn sort_files(
    io: &impl Storage,
    head: Option<&Chunk>,
    bytes: usize,
    rows: &mut [Name],
) -> Option<()> {
    let index = ChunkIndex::new(head, bytes);
    order::sort(io, &Names::Files(&index), rows)
}

#[derive(Default)]
pub struct Rows {
    index: Vec<Name>,
    chunks: Option<StableOwner<Chunk>>,
}

impl Rows {
    pub fn len(&self) -> usize {
        self.index.len()
    }

    pub fn get(&self, i: usize) -> Option<&[u8]> {
        let offset = *self.index.get(i)?;
        Some(offset.in_chain(self.chunks.as_deref())?.to_bytes())
    }

    pub fn find(&self, name: &[u8]) -> i32 {
        (0..self.len())
            .find(|&i| self.get(i) == Some(name))
            .unwrap_or(0) as i32
    }

    pub fn scan(io: &impl Storage, path: &CStr, picker: bool, buf: &mut Scratch) -> Option<Self> {
        let mut root = io.open(path)?;
        if !root.directory() {
            return None;
        }
        root.rewind();
        let mut chunks: Option<Box<Chunk>> = None;
        let mut tail = &mut chunks;
        let mut count = 0;
        let mut retried = false;
        loop {
            let cursor = root.position();
            let next = root.next();
            if next.is_none() {
                // Failed placement has already been destroyed. End the
                // empty loan before inspecting or repositioning the parent.
                drop(next);
                if retried || !root.read_error() || !root.seek(cursor) {
                    break;
                }
                retried = true;
                continue;
            }
            let entry = next?;
            let len = entry.name(buf);
            if len == 0 {
                continue;
            }
            let dir = entry.directory();
            let name = buf.get(..len)?;
            if !listed(name, dir, picker, io.show_hidden()) {
                continue;
            }
            let bytes = len + usize::from(dir) + 1;
            if tail
                .as_ref()
                .is_some_and(|chunk| bytes > chunk.data.len() - chunk.used)
            {
                tail = &mut tail.as_mut()?.next;
            }
            if tail.is_none() {
                *tail = Some(crate::app::stable_owner::initialized(|| Chunk {
                    data: [0; CHUNK_BYTES],
                    used: 0,
                    next: None,
                })?);
            }
            let chunk = tail.as_mut()?;
            let out = &mut chunk.data[chunk.used..][..bytes];
            out[..len].copy_from_slice(name);
            if dir {
                out[len] = b'/';
            }
            chunk.used += bytes;
            count += 1;
        }
        drop(root);
        let mut rows = Self {
            index: Vec::new(),
            chunks: chunks.map(StableOwner::from),
        };
        rows.index.try_reserve_exact(count).ok()?;
        let mut base = 0usize;
        let mut current = rows.chunks.as_deref();
        while let Some(chunk) = current {
            let mut data = &chunk.data[..chunk.used];
            while !data.is_empty() {
                let name = CStr::from_bytes_until_nul(data).ok()?;
                rows.index.push(Name(base + (chunk.used - data.len())));
                data = &data[name.to_bytes_with_nul().len()..];
            }
            base = base.checked_add(chunk.data.len())?;
            current = chunk.next.as_deref();
        }
        sort_files(
            io,
            rows.chunks.as_deref(),
            base,
            rows.index.get_mut(..count)?,
        )?;
        Some(rows)
    }
}

fn listed(name: &[u8], dir: bool, picker: bool, hidden: bool) -> bool {
    if name.is_empty()
        || name.contains(&0)
        || (!hidden && name[0] == b'.')
        || name == b"System Volume Information"
    {
        return false;
    }
    if dir {
        return true;
    }
    if picker {
        return name
            .last_chunk::<4>()
            .is_some_and(|s| s.eq_ignore_ascii_case(b".bin"));
    }
    home_books::book_kind(name).is_some() || image_path(name)
}

pub fn join(base: &[u8], entry: &[u8]) -> Option<Text> {
    let mut path = Text::default();
    let slash: &[u8] = if base.ends_with(b"/") { b"" } else { b"/" };
    path.assign_parts(&[base, slash, entry]).ok()?;
    Some(path)
}

fn remove_book(io: &impl Storage, path: &Text) -> Option<()> {
    let cache = io.cache_path(path.bytes())?;
    if !io.remove(path.card_name()) {
        return None;
    }
    io.sleep_image_changed(path.bytes());
    if !cache.is_empty() && io.exists(cache.card_name()) {
        // Cache cleanup is best effort. A clipping failure still stops the walk.
        io.remove_tree(cache.card_name());
    }
    io.delete_clippings(path.bytes()).then_some(())
}

enum Visit {
    Scan(Text),
    Remove(Text),
}

pub fn delete(io: &impl Storage, path: Text, buf: &mut Scratch) -> Option<()> {
    let directory = io.open(path.card_name())?.directory();
    if !directory {
        return remove_book(io, &path);
    }
    let mut stack = Vec::new();
    stack.try_reserve_exact(16).ok()?;
    stack.push(Visit::Scan(path));
    while let Some(visit) = stack.pop() {
        let path = match visit {
            Visit::Remove(path) => {
                if !io.rmdir(path.card_name()) {
                    return None;
                }
                continue;
            }
            Visit::Scan(path) => path,
        };
        let mut dir = io.open(path.card_name())?;
        if !dir.directory() {
            return None;
        }
        stack.push(Visit::Remove(Text::copy(path.bytes()).ok()?));
        dir.rewind();
        while let Some(entry) = dir.next() {
            // Deletion uses the terminated buffer, even when getName returns zero.
            entry.name(buf);
            let name = CStr::from_bytes_until_nul(buf).ok()?.to_bytes();
            if matches!(name, b"." | b"..") {
                continue;
            }
            let child = join(path.bytes(), name)?;
            let folder = entry.directory();
            drop(entry);
            if folder {
                stack.try_reserve(1).ok()?;
                stack.push(Visit::Scan(child));
            } else {
                remove_book(io, &child)?;
            }
        }
    }
    Some(())
}

pub(in crate::app) fn ordered_names(io: &impl Storage, texts: &[Text]) -> Option<Vec<Name>> {
    let mut names = Vec::new();
    names.try_reserve_exact(texts.len()).ok()?;
    names.extend((0..texts.len()).map(Name));
    order::sort(io, &Names::Viewer(texts), &mut names)?;
    Some(names)
}
