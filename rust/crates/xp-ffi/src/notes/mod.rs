// SAFETY(unsafe_code): The dictionary lends C++ string views, a HalFile and HAL services.
//! The dictionary owns the text and the stack HalFile for one synchronous append.
extern crate alloc;
use crate::app::abi::Text;
use alloc::vec::Vec;
use core::ffi::CStr;
mod record;
mod recovery;

// Constructed only as part of the lookup loan, never from arbitrary Text.
#[repr(transparent)]
struct Field(Text);
impl Field {
    fn bytes(&self) -> &[u8] {
        // SAFETY: VocabularyStore lends these string views until append returns.
        unsafe { self.0.bytes() }.unwrap_or_default()
    }
}

#[repr(C)]
struct Lookup {
    word: Field,
    headword: Field,
    definition: Field,
    title: Field,
    author: Field,
    series: Field,
    chapter: Field,
    index: f32,
    offset: u32,
    page: u16,
    spine: u16,
    html: bool,
}

#[repr(C)]
struct File {
    _opaque: [u8; 0],
}

extern "C" {
    fn xp_notes_open(file: &mut File) -> bool;
    fn xp_notes_size(file: &mut File) -> usize;
    fn xp_notes_seek(file: &mut File, offset: usize) -> bool;
    fn xp_notes_read(file: &mut File, out: *mut u8, len: usize) -> bool;
    fn xp_notes_last(file: &mut File) -> i32;
    fn xp_notes_truncate(file: &mut File, size: usize) -> bool;
    fn xp_notes_write(file: &mut File, data: *const u8, len: usize) -> bool;
    fn xp_notes_newline(file: &mut File) -> bool;
    fn xp_notes_close(file: &mut File) -> bool;
    fn xp_notes_log(message: *const core::ffi::c_char);
    fn xp_notes_id(id: &mut [u8; 33]) -> i64;
    fn xp_notes_index(index: f32, out: &mut [u8; 32]) -> usize;
    fn xp_notes_heap(len: usize) -> bool;
    fn xp_notes_plain(bytes: *mut u8, len: usize) -> usize;
}

fn log(message: &CStr) {
    // SAFETY: LOG_ERR consumes the terminated string before returning.
    unsafe { xp_notes_log(message.as_ptr()) }
}

fn identity(id: &mut [u8; 33]) -> i64 {
    // SAFETY: the native formatter fills exactly 32 hex digits and a terminator.
    unsafe { xp_notes_id(id) }
}

fn series_index(index: f32, number: &mut [u8; 32]) -> &[u8] {
    // SAFETY: snprintf is bounded to the array and returns the stored length.
    let n = unsafe { xp_notes_index(index, number) };
    &number[..n.min(number.len())]
}

impl File {
    fn last(&mut self) -> i32 {
        // SAFETY: the enclosing append owns this live HalFile.
        unsafe { xp_notes_last(self) }
    }
    fn newline(&mut self) -> bool {
        // SAFETY: preserve the single-byte write overload on the same open file.
        unsafe { xp_notes_newline(self) }
    }
    fn size(&mut self) -> usize {
        // SAFETY: the enclosing append owns this live HalFile.
        unsafe { xp_notes_size(self) }
    }
    fn seek(&mut self, at: usize) -> bool {
        // SAFETY: the enclosing append owns this live HalFile.
        unsafe { xp_notes_seek(self, at) }
    }
    fn read(&mut self, out: &mut [u8]) -> bool {
        // SAFETY: HalFile writes at most out.len() bytes during this call.
        unsafe { xp_notes_read(self, out.as_mut_ptr(), out.len()) }
    }
    fn write(&mut self, data: &[u8]) -> bool {
        // SAFETY: HalFile only borrows the initialized prefix during write.
        unsafe { xp_notes_write(self, data.as_ptr(), data.len()) }
    }
    fn truncate(&mut self, size: usize) -> bool {
        // SAFETY: the enclosing append owns this live HalFile.
        unsafe { xp_notes_truncate(self, size) }
    }
    fn append(&mut self, lookup: &Lookup, definition: &[u8], truncated: bool) -> bool {
        // SAFETY: the caller lends an empty HalFile, destroyed by its native owner on all exits.
        if !unsafe { xp_notes_open(self) } {
            log(c"Cannot open vocabulary history");
            return false;
        }
        if !self.recover() {
            log(c"Failed to recover vocabulary file tail");
            return false;
        }
        let original = self.size();
        let written = record::write(self, lookup, definition, truncated);
        if !written && !self.truncate(original) {
            log(c"Failed to restore partial vocabulary record");
        }
        // SAFETY: the file is open and remains constructed after close.
        let closed = unsafe { xp_notes_close(self) };
        if !closed {
            log(c"Failed to flush vocabulary record");
        }
        if !written {
            log(c"Could not append vocabulary record");
        }
        written && closed
    }
}

fn space(c: u8) -> bool {
    matches!(c, b' ' | 9..=13)
}

// Scan complete tags, including quoted attributes and comments. An entity
// straddling the window is left for the next window.
fn prefix(source: &[u8], budget: usize) -> (usize, Option<usize>) {
    let end = xp_core::utf8::safe_truncate(&source[..source.len().min(budget)]);
    let mut first = None;
    let mut pos = 0;
    while pos < end {
        let byte = source[pos];
        if byte == b'<' {
            if pos + 1 == end && end < source.len() {
                break;
            }
            if source
                .get(pos + 1)
                .is_some_and(|c| c.is_ascii_alphabetic() || matches!(c, b'/' | b'!' | b'?'))
            {
                let tag = &source[pos..end];
                let close = if let Some(comment) = tag.strip_prefix(b"<!--") {
                    comment.windows(3).position(|s| s == b"-->").map(|i| i + 6)
                } else {
                    let mut quote = 0;
                    tag.iter().position(|&c| {
                        if quote != 0 {
                            if c == quote {
                                quote = 0;
                            }
                        } else if matches!(c, b'"' | b'\'') {
                            quote = c;
                        } else if c == b'>' {
                            return true;
                        }
                        false
                    })
                };
                let Some(close) = close else { break };
                pos += close + 1;
                continue;
            }
        }
        if !space(byte) {
            first.get_or_insert(pos);
        }
        pos += 1;
    }
    if pos < source.len() {
        for i in (pos.saturating_sub(18)..pos).rev() {
            match source[i] {
                b';' => break,
                b'&' => {
                    pos = i;
                    break;
                }
                _ => {}
            }
        }
    }
    (pos, first)
}

fn html(file: &mut File, lookup: &Lookup, text: &[u8]) -> bool {
    let (_, Some(first)) = prefix(text, 16384) else {
        return false;
    };
    let (end, _) = prefix(text, 4096);
    let (start, end) = if first < end {
        (0, end)
    } else {
        (first, first + prefix(&text[first..], 4096).0)
    };
    if start >= end {
        return false;
    }
    let source = &text[start..end];
    // SAFETY: only a bounded length is passed to the heap probe.
    if !unsafe { xp_notes_heap(source.len()) } {
        log(c"Not enough memory to export formatted definition");
        return false;
    }
    // Match libstdc++ short strings without allocating for tiny fragments.
    let mut short = [0; 15];
    let mut owned = Vec::new();
    let bytes = if source.len() <= short.len() {
        let out = &mut short[..source.len()];
        out.copy_from_slice(source);
        out
    } else {
        // libstdc++ grows from 15 to at least 30 and reserves the terminator.
        let capacity = source.len().max(short.len() * 2) + 1;
        if owned.try_reserve_exact(capacity).is_err() {
            return false;
        }
        owned.extend_from_slice(source);
        owned.as_mut_slice()
    };
    // SAFETY: the dictionary converter overwrites only this exclusive buffer.
    let n = unsafe { xp_notes_plain(bytes.as_mut_ptr(), bytes.len()) };
    let Some(plain) = bytes.get_mut(..n) else {
        return false;
    };
    for c in plain.iter_mut() {
        if *c == 1 {
            *c = b' ';
        }
    }
    plain.iter().any(|&c| !space(c)) && file.append(lookup, plain, end < text.len())
}

#[cfg_attr(any(not(feature = "app-test"), feature = "notes-test"), no_mangle)]
unsafe extern "C" fn xp_notes_append(file: &mut File, lookup: &Lookup) -> bool {
    let definition = lookup.definition.bytes();
    if lookup.word.bytes().is_empty() || definition.is_empty() {
        return false;
    }
    if lookup.html {
        html(file, lookup, definition)
    } else {
        file.append(lookup, definition, false)
    }
}
