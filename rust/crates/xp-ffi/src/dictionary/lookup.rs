extern crate alloc;
use super::{
    abi::*,
    bytes,
    engine::{self, Location},
    lifecycle::{self, Append, Session},
    DataStorage, File, MaybeUninit, Query, SearchStorage,
};
use alloc::vec::Vec;
use core::ffi::c_void;
#[repr(C)]
#[derive(Clone, Copy)]
pub(super) struct View {
    pub data: *const u8,
    pub len: usize,
}

#[repr(C)]
pub struct Lookup {
    pub(super) context: *mut c_void,
    word_bytes: usize,
    string_size: usize,
    free: usize,
    largest: usize,
    pub(super) open: bool,
    entries: bool,
    pub(super) synonyms: bool,
    html: bool,
    count: *mut usize,
    word: *mut u8,
    pub(super) files: [File; 4],
}

unsafe extern "C" {
    pub(super) fn xp_dict_search_open_file(ctx: *mut c_void, slot: u8) -> bool;
    pub(super) fn xp_dict_search_close_file(ctx: *mut c_void, slot: u8);
    pub(super) fn xp_dict_search_syn_error(ctx: *mut c_void);
    fn xp_dict_search_seek_error(ctx: *mut c_void, synonym: bool, position: u32);
    fn xp_dict_search_prepare_append(
        ctx: *mut c_void,
        word: *const u8,
        location: Location,
        append: *mut Append,
    );
    fn xp_dict_search_append_error(ctx: *mut c_void, status: u8, bytes: usize);
    fn xp_dict_search_headword(ctx: *mut c_void, index: usize) -> View;
    fn xp_dict_search_close(ctx: *mut c_void);
    fn xp_dict_search_title(ctx: *mut c_void, title: View);
    pub(super) fn xp_dict_location(ctx: *mut c_void, index: usize) -> Location;
    fn xp_dict_search_resize(
        ctx: *mut c_void,
        reserve: usize,
        length: usize,
        capacity: *mut usize,
    ) -> *mut u8;
    fn xp_dict_search_diagnostic(ctx: *mut c_void, event: u8, bytes: u32, count: u32);
    fn xp_dict_search_drop(ctx: *mut c_void);
}

struct Probe<'a> {
    io: &'a Lookup,
    session: Session,
    low_memory: bool,
}
impl Lookup {
    unsafe fn append(&self, word: &[u8], location: Location, low_memory: &mut bool) -> bool {
        let io = self;
        let mut data = MaybeUninit::uninit();
        xp_dict_search_prepare_append(io.context, word.as_ptr(), location, data.as_mut_ptr());
        let status = lifecycle::append(data.assume_init_ref(), location.offset, location.size);
        if status == XP_DICTIONARY_APPEND_OK {
            return true;
        }
        *low_memory = status == XP_DICTIONARY_APPEND_LOW_MEMORY;
        xp_dict_search_append_error(io.context, status, data.assume_init_ref().bytes);
        false
    }
}
impl Probe<'_> {
    unsafe fn search(&mut self, word: &[u8], synonyms: bool) -> bool {
        let io = self.io;
        if synonyms && !lifecycle::session(io, &mut self.session, true) {
            return self.session.syn_failed;
        }
        // SAFETY: the dictionary lends its dedicated word buffer exclusively
        // to this search. Append copies each terminated word synchronously.
        let scratch = core::slice::from_raw_parts_mut(io.word, XP_DICTIONARY_WORD_BYTES);
        engine::search(
            &io.files,
            &self.session,
            scratch,
            word,
            synonyms,
            |head, location| io.append(head, location, &mut self.low_memory),
            |syn, at| xp_dict_search_seek_error(io.context, syn, at),
        )
    }
}
impl Lookup {
    fn headword(&self, index: usize) -> &[u8] {
        // SAFETY: the caller only requests populated entries. They are stable through combination.
        unsafe {
            let v = xp_dict_search_headword(self.context, index);
            bytes(v.data, v.len)
        }
    }
    fn title(&self, word: &[u8]) {
        let view = View {
            data: word.as_ptr(),
            len: word.len(),
        };
        // SAFETY: the native destination copies this view without retaining it.
        unsafe { xp_dict_search_title(self.context, view) }
    }
    fn log(&self, event: u8, a: u32, b: u32) {
        unsafe { xp_dict_search_diagnostic(self.context, event, a, b) }
    }
    // The native buffer moves into the payload after lookup. Grow it before
    // lending the label span, and end the loan before any definition read.
    fn label(&self, index: usize, start: usize, required: usize, end: usize) -> bool {
        let head = self.headword(index);
        let mut capacity = 0;
        // SAFETY: headwords and the output are disjoint. The adapter returns
        // initialized storage through end, or null on allocation failure.
        let out = unsafe { xp_dict_search_resize(self.context, required, end, &mut capacity) };
        if out.is_null() || end > capacity || start > end {
            return false;
        }
        // SAFETY: this slice is within the above exclusive loan.
        let label = unsafe { core::slice::from_raw_parts_mut(out.add(start), end - start) };
        let mut remaining = label;
        let mut push = |s: &[u8]| {
            let Some(dst) = remaining.split_off_mut(..s.len()) else {
                return false;
            };
            dst.copy_from_slice(s);
            true
        };
        if self.html {
            push(b"<h2>")
                && head.iter().all(|b| {
                    push(xp_core::book_io::txt::escape(*b).unwrap_or(core::slice::from_ref(b)))
                })
                && push(b"</h2>")
        } else {
            (start == 0 || push(b"\n\n")) && push(b"\x01") && push(head) && push(b"\n")
        }
    }
}

#[inline(never)]
unsafe fn read(query: &Query, io: &Lookup, index: usize, append: bool, length: &mut usize) -> u8 {
    let mut storage = MaybeUninit::<DataStorage>::uninit();
    let mut data = MaybeUninit::uninit();
    xp_dict_data_init(
        query.dictionary,
        query.output,
        xp_dict_location(io.context, index),
        append,
        storage.as_mut_ptr(),
        data.as_mut_ptr(),
    );
    let data = data.assume_init();
    let status = super::definition::definition(&data);
    *length = super::definition::xp_dict_data_output_length(data.context);
    status
}

unsafe extern "C" {
    fn xp_dict_search_init(query: *const Query, storage: *mut SearchStorage, out: *mut Lookup);
    fn xp_dict_data_init(
        dictionary: *mut c_void,
        output: *mut c_void,
        location: Location,
        append: bool,
        storage: *mut DataStorage,
        out: *mut super::definition::Definition,
    );
}

impl Drop for Lookup {
    fn drop(&mut self) {
        // SAFETY: all four native file loans end here, before storage leaves scope.
        unsafe { xp_dict_search_drop(self.context) }
    }
}

#[inline(never)]
pub(super) unsafe fn lookup(query: &Query) -> u8 {
    let mut storage = MaybeUninit::<SearchStorage>::uninit();
    let mut io = MaybeUninit::uninit();
    xp_dict_search_init(query, storage.as_mut_ptr(), io.as_mut_ptr());
    let io = io.assume_init();
    find(query, &io)
}
#[inline(always)]
unsafe fn find(query: &Query, io: &Lookup) -> u8 {
    let working = io
        .word_bytes
        .saturating_mul(5)
        .saturating_add(6 * io.string_size)
        .saturating_add(8192);
    if io.free < working || io.largest < io.word_bytes.saturating_mul(2) {
        io.log(XP_DICTIONARY_LOOKUP_EVENT_WORKING_SET, working as u32, 0);
        return XP_DICTIONARY_LOOKUP_LOW_MEMORY;
    }
    let original = bytes(query.text.data, query.text.len);
    // Match libstdc++ short-string storage and the original long query allocation.
    let mut short = [0; 15];
    let mut long = Vec::new();
    let scratch = if original.len() <= short.len() {
        &mut short[..original.len()]
    } else {
        if long.try_reserve_exact(original.len()).is_err() {
            return XP_DICTIONARY_LOOKUP_LOW_MEMORY;
        }
        long.resize(original.len(), 0);
        long.as_mut_slice()
    };
    scratch.copy_from_slice(original);
    let (start, end) = engine::clean_bounds(scratch);
    if start == end || !io.open {
        return XP_DICTIONARY_LOOKUP_NOT_FOUND;
    }
    if !io.entries {
        io.log(XP_DICTIONARY_LOOKUP_EVENT_MISSING_ENTRIES, 0, 0);
        return XP_DICTIONARY_LOOKUP_READ_ERROR;
    }
    *io.count = 0;
    let mut probe = Probe {
        io,
        session: Session::default(),
        low_memory: false,
    };
    if !lifecycle::session(io, &mut probe.session, false) {
        return XP_DICTIONARY_LOOKUP_READ_ERROR;
    }
    let mut from_syn = false;
    let mut failed = false;
    let mut word = &mut scratch[start..end];
    let mut lowered = false;
    loop {
        failed |= probe.search(word, false);
        if *io.count == 0 && !probe.low_memory && io.synonyms {
            failed |= probe.search(word, true);
            from_syn = *io.count != 0;
        }
        if probe.low_memory {
            break;
        }
        if *io.count > 0 {
            io.title(if from_syn { word } else { io.headword(0) });
            break;
        }
        if lowered {
            scratch.copy_from_slice(original);
            engine::clean_bounds(scratch);
            break;
        }
        let n = engine::lower(word);
        if n == 0 {
            break;
        }
        word = &mut word[..n];
        lowered = true;
    }
    if *io.count == 0 && !probe.low_memory {
        engine::stems(&mut scratch[start..end], |word| {
            failed |= probe.search(word, false);
            probe.low_memory || *io.count != 0
        });
        if *io.count != 0 && !probe.low_memory {
            io.title(io.headword(0))
        }
    }
    xp_dict_search_close(io.context);

    if probe.low_memory {
        return XP_DICTIONARY_LOOKUP_LOW_MEMORY;
    }
    if *io.count == 0 {
        return if failed {
            XP_DICTIONARY_LOOKUP_READ_ERROR
        } else {
            XP_DICTIONARY_LOOKUP_NOT_FOUND
        };
    }
    if *io.count > 1 || from_syn {
        #[inline(never)]
        unsafe fn combine(query: &Query, io: &Lookup, count: usize) -> u8 {
            let entry_size = |i, separator: usize| {
                let head = io.headword(i);
                let label = if io.html {
                    9 + xp_core::book_io::txt::escaped_size(head)
                } else {
                    separator + 2 + head.len()
                };
                let raw = xp_dict_location(io.context, i).size as usize;
                (label, label + raw.min(XP_DICTIONARY_MAX_DEFINITION_BYTES))
            };
            let mut reserve = 0;
            for i in 0..count {
                let (_, size) = entry_size(i, 2);
                if size <= XP_DICTIONARY_MAX_DEFINITION_BYTES - reserve {
                    reserve += size;
                }
            }
            if super::definition::xp_dict_heap() < reserve + 8192 {
                io.log(XP_DICTIONARY_LOOKUP_EVENT_LOW_HEAP, reserve as u32, 0);
                return XP_DICTIONARY_LOOKUP_LOW_MEMORY;
            }
            let mut capacity = 0;
            xp_dict_search_resize(io.context, reserve, 0, &mut capacity);
            if capacity < reserve {
                return XP_DICTIONARY_LOOKUP_LOW_MEMORY;
            }
            let mut length = 0;
            for i in 0..count {
                let separator = if length == 0 { 0 } else { 2 };
                let (label, size) = entry_size(i, separator);
                let required = length + size;
                if required > XP_DICTIONARY_MAX_DEFINITION_BYTES {
                    io.log(XP_DICTIONARY_LOOKUP_EVENT_SKIP_ENTRY, 0, 0);
                    continue;
                }
                if required > capacity {
                    let allocation = required.max(capacity.saturating_mul(2)).saturating_add(1);
                    if super::definition::xp_dict_heap() < allocation.saturating_add(8192) {
                        io.log(XP_DICTIONARY_LOOKUP_EVENT_LOW_HEAP, required as u32, 0);
                        return XP_DICTIONARY_LOOKUP_LOW_MEMORY;
                    }
                }
                if !io.label(i, length, required, length + label) {
                    return XP_DICTIONARY_LOOKUP_LOW_MEMORY;
                }
                let previous = length;
                let status = read(query, io, i, true, &mut length);
                if status != XP_DICTIONARY_LOOKUP_FOUND {
                    length = previous;
                }
                xp_dict_search_resize(io.context, 0, length, &mut capacity);
                if !matches!(
                    status,
                    XP_DICTIONARY_LOOKUP_FOUND
                        | XP_DICTIONARY_LOOKUP_ENTRY_CAP
                        | XP_DICTIONARY_LOOKUP_NOT_FOUND
                ) {
                    return status;
                }
            }
            if length != 0 {
                return XP_DICTIONARY_LOOKUP_FOUND;
            }
            read(query, io, 0, false, &mut length)
        }
        combine(query, io, *io.count)
    } else {
        read(query, io, 0, false, &mut 0)
    }
}
