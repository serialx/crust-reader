use super::{allocate, Box, Text, Vec};
use crate::app::{home_books, image_path, stable_owner::StableOwner};
use core::ffi::CStr;

pub const LIMIT: usize = 500;
pub type Scratch = [u8; LIMIT];

pub fn scratch() -> Option<Box<Scratch>> {
    // Zero is valid for every byte. Keep the scan buffer off the loop stack.
    unsafe { allocate(|p: *mut Scratch| p.write_bytes(0, 1)) }
}

/// An open HAL handle. Drop closes it under the storage mutex.
pub trait File: Sized {
    fn directory(&self) -> bool;
    fn rewind(&mut self);
    fn position(&self) -> usize;
    fn next(&mut self) -> Option<Self>;
    fn read_error(&self) -> bool;
    fn seek(&mut self, cursor: usize) -> bool;
    fn name(&self, buffer: &mut Scratch) -> usize;
}

pub trait Storage {
    type Handle: File;
    fn open(&self, path: &[u8]) -> Option<Self::Handle>;
    fn show_hidden(&self) -> bool;
    // Keep the existing std::sort and directoryEntryLess for numeric ties.
    fn sort(&self, entries: &mut [Name<'_>]);
    fn exists(&self, path: &[u8]) -> bool;
    fn cache_path(&self, path: &[u8]) -> Option<Text>;
    fn remove(&self, path: &[u8]) -> bool;
    fn remove_tree(&self, path: &[u8]) -> bool;
    fn rmdir(&self, path: &[u8]) -> bool;
    fn sleep_image_changed(&self, path: &[u8]);
    fn move_book(&self, old: &[u8], new: &[u8]) -> bool {
        super::clippings_facade::storage(|s| s.move_book_with_state(old, new)).unwrap_or(false)
    }
    fn delete_clippings(&self, path: &[u8]) -> bool {
        super::clippings_facade::storage(|s| s.delete_for_path(path, b"epub")).unwrap_or(false)
    }
}

struct Chunk {
    data: [u8; 1024],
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

// The sorter can permute the pointers but cannot construct one or retain it.
#[repr(transparent)]
pub struct Name<'a>(*const u8, core::marker::PhantomData<&'a [u8]>);

impl Name<'_> {
    #[cfg(test)]
    pub fn bytes(&self) -> &[u8] {
        // Each pointer starts a terminated name in the borrowed chunk chain.
        unsafe { CStr::from_ptr(self.0.cast()).to_bytes() }
    }
}

#[derive(Default)]
pub struct Rows {
    index: Vec<*const u8>,
    chunks: Option<StableOwner<Chunk>>,
}

impl Rows {
    pub fn len(&self) -> usize {
        self.index.len()
    }

    pub fn get(&self, i: usize) -> Option<&[u8]> {
        // The index is built after the last mutation of the boxed chunks.
        // Both are private and destroyed together, without moving the bytes.
        Some(unsafe { CStr::from_ptr((*self.index.get(i)?).cast()).to_bytes() })
    }

    pub fn find(&self, name: &[u8]) -> i32 {
        (0..self.len())
            .find(|&i| self.get(i) == Some(name))
            .unwrap_or(0) as i32
    }

    pub fn scan(io: &impl Storage, path: &[u8], picker: bool, buf: &mut Scratch) -> Option<Self> {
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
            let Some(entry) = root.next() else {
                if retried || !root.read_error() || !root.seek(cursor) {
                    break;
                }
                retried = true;
                continue;
            };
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
                // Initialize the byte array in place and write both remaining fields.
                *tail = Some(unsafe {
                    allocate(|p: *mut Chunk| {
                        (&raw mut (*p).data).write_bytes(0, 1);
                        (&raw mut (*p).used).write(0);
                        (&raw mut (*p).next).write(None);
                    })
                }?);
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
        let mut current = rows.chunks.as_deref();
        while let Some(chunk) = current {
            let mut data = &chunk.data[..chunk.used];
            while !data.is_empty() {
                let name = CStr::from_bytes_until_nul(data).ok()?;
                rows.index.push(data.as_ptr());
                data = &data[name.to_bytes_with_nul().len()..];
            }
            current = chunk.next.as_deref();
        }
        if count != 0 {
            // Name is one transparent, non-null, shared pointer. The exclusive
            // index loan ends before any chunk can be released.
            io.sort(unsafe {
                core::slice::from_raw_parts_mut(rows.index.as_mut_ptr().cast(), count)
            });
        }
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

fn remove_book(io: &impl Storage, path: &[u8]) -> Option<()> {
    let cache = io.cache_path(path)?;
    if !io.remove(path) {
        return None;
    }
    io.sleep_image_changed(path);
    if !cache.is_empty() && io.exists(cache.bytes()) {
        // Cache cleanup is best effort. A clipping failure still stops the walk.
        io.remove_tree(cache.bytes());
    }
    io.delete_clippings(path).then_some(())
}

enum Visit {
    Scan(Text),
    Remove(Text),
}

pub fn delete(io: &impl Storage, path: Text, buf: &mut Scratch) -> Option<()> {
    let directory = io.open(path.bytes())?.directory();
    if !directory {
        return remove_book(io, path.bytes());
    }
    let mut stack = Vec::new();
    stack.try_reserve_exact(16).ok()?;
    stack.push(Visit::Scan(path));
    while let Some(visit) = stack.pop() {
        let path = match visit {
            Visit::Remove(path) => {
                if !io.rmdir(path.bytes()) {
                    return None;
                }
                continue;
            }
            Visit::Scan(path) => path,
        };
        let mut dir = io.open(path.bytes())?;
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
                remove_book(io, child.bytes())?;
            }
        }
    }
    Some(())
}

pub(in crate::app) fn ordered_names(io: &impl Storage, texts: &[Text]) -> Option<Vec<*const u8>> {
    let mut names = Vec::new();
    names.try_reserve_exact(texts.len()).ok()?;
    names.extend(texts.iter().map(|t| t.wire().data));
    if !names.is_empty() {
        // Name is transparent. All strings stay live through the sort.
        io.sort(unsafe { core::slice::from_raw_parts_mut(names.as_mut_ptr().cast(), names.len()) });
    }
    Some(names)
}
