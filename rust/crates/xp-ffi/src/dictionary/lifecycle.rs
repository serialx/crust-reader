use super::{
    abi::*,
    engine::{self, Scan},
    registry::Registry,
    File, IndexStorage, MaybeUninit, OpenStorage, State, View,
};
use core::ffi::c_void;
#[repr(C)]
pub struct Open {
    context: *mut c_void,
    registry: Registry,
    plain: *mut bool,
    syn: *mut bool,
    html: *mut bool,
    inline_types: *mut bool,
}

unsafe extern "C" {
    fn xp_dict_open_exists(ctx: *mut c_void, kind: u8) -> bool;
    fn xp_dict_open_ifo(ctx: *mut c_void, file: *mut File) -> bool;
    fn xp_dict_open_close_ifo(ctx: *mut c_void);
    fn xp_dict_open_length(ctx: *mut c_void) -> usize;
    fn xp_dict_open_allocate(ctx: *mut c_void) -> bool;
    fn xp_dict_open_finish(ctx: *mut c_void);
    fn xp_dict_open_diagnostic(ctx: *mut c_void, event: u8, length: usize);
    fn xp_dict_open_drop(ctx: *mut c_void);
}

unsafe extern "C" {
    fn xp_dict_open_init(
        dict: *mut c_void,
        folder: View,
        storage: *mut OpenStorage,
        out: *mut Open,
    );
    fn xp_dict_index_init(
        dict: *mut c_void,
        syn: bool,
        storage: *mut IndexStorage,
        out: *mut Index,
    );
    fn xp_dict_syn_error(dict: *mut c_void);
}

impl Drop for Open {
    fn drop(&mut self) {
        // SAFETY: the descriptor owns one placement in the enclosing frame.
        unsafe { xp_dict_open_drop(self.context) }
    }
}

#[inline(never)]
pub(super) unsafe fn open(dictionary: *mut c_void, folder: View) -> bool {
    let mut storage = MaybeUninit::<OpenStorage>::uninit();
    let mut io = MaybeUninit::uninit();
    xp_dict_open_init(dictionary, folder, storage.as_mut_ptr(), io.as_mut_ptr());
    let io = io.assume_init();
    *io.syn = false;
    *io.html = false;
    if !io.registry.resolve(super::bytes(folder.data, folder.len)) {
        xp_dict_open_diagnostic(io.context, XP_DICTIONARY_OPEN_EVENT_MISSING_FOLDER, 0);
        return false;
    }
    if !xp_dict_open_exists(io.context, XP_DICTIONARY_EXISTS_INDEX) {
        xp_dict_open_diagnostic(io.context, XP_DICTIONARY_OPEN_EVENT_MISSING_INDEX, 0);
        return false;
    }
    *io.plain = xp_dict_open_exists(io.context, XP_DICTIONARY_EXISTS_PLAIN);
    if !*io.plain && !xp_dict_open_exists(io.context, XP_DICTIONARY_EXISTS_COMPRESSED) {
        xp_dict_open_diagnostic(io.context, XP_DICTIONARY_OPEN_EVENT_MISSING_DATA, 0);
        return false;
    }
    let mut file = MaybeUninit::uninit();
    let facts = if xp_dict_open_ifo(io.context, file.as_mut_ptr()) {
        let facts = engine::xp_dictionary_ifo(file.assume_init_ref());
        xp_dict_open_close_ifo(io.context);
        facts
    } else {
        0
    };
    *io.inline_types = facts & XP_DICTIONARY_IFO_INLINE != 0;
    if facts & XP_DICTIONARY_IFO_OFFSETS64 != 0 {
        xp_dict_open_diagnostic(io.context, XP_DICTIONARY_OPEN_EVENT_OFFSETS64, 0);
        return false;
    }
    let n = xp_dict_open_length(io.context);
    if n > XP_DICTIONARY_PATH_BYTES - XP_DICTIONARY_LONGEST_SUFFIX_BYTES - 1 {
        xp_dict_open_diagnostic(io.context, XP_DICTIONARY_OPEN_EVENT_PATH_LENGTH, n);
        return false;
    }
    *io.syn = xp_dict_open_exists(io.context, XP_DICTIONARY_EXISTS_SYNONYMS);
    *io.html = facts & XP_DICTIONARY_IFO_HTML != 0;
    if !xp_dict_open_allocate(io.context) {
        xp_dict_open_diagnostic(io.context, XP_DICTIONARY_OPEN_EVENT_ALLOCATION, 0);
        return false;
    }
    xp_dict_open_finish(io.context);
    true
}

#[repr(C)]
pub struct Index {
    context: *mut c_void,
    source: File,
    sidecar: File,
}

unsafe extern "C" {
    fn xp_dict_index_open_source(ctx: *mut c_void) -> bool;
    fn xp_dict_index_open_sidecar(ctx: *mut c_void) -> bool;
    fn xp_dict_index_start(ctx: *mut c_void, buffer: *mut *mut u8, length: *mut usize) -> u8;
    fn xp_dict_index_finish(ctx: *mut c_void, status: u8, scan: *const Scan);
    fn xp_dict_index_drop(ctx: *mut c_void);
}

pub(super) fn magic(syn: bool) -> u32 {
    if syn {
        u32::from_le_bytes(*b"SIDX")
    } else {
        u32::from_le_bytes(*b"QIDX")
    }
}

impl Drop for Index {
    fn drop(&mut self) {
        // SAFETY: the scan and any yield have finished before the files close.
        unsafe { xp_dict_index_drop(self.context) }
    }
}

type Yield = Option<unsafe extern "C" fn(*mut c_void)>;
#[inline(never)]
unsafe fn sidecar(
    dictionary: *mut c_void,
    syn: bool,
    build: bool,
    yield_fn: Yield,
    ctx: *mut c_void,
) -> u8 {
    let mut storage = MaybeUninit::<IndexStorage>::uninit();
    let mut io = MaybeUninit::uninit();
    xp_dict_index_init(dictionary, syn, storage.as_mut_ptr(), io.as_mut_ptr());
    let io = io.assume_init();
    if !xp_dict_index_open_source(io.context) {
        if build {
            XP_DICTIONARY_INDEX_READ_ERROR
        } else {
            0
        }
    } else if !build {
        let size = io.source.size() as u32;
        if !xp_dict_index_open_sidecar(io.context) {
            1
        } else {
            let h = engine::header(&io.sidecar, magic(syn), XP_DICTIONARY_SAMPLE_INTERVAL);
            u8::from(!h.valid || h.source_size != size)
        }
    } else {
        let mut buffer = core::ptr::null_mut();
        let mut length = 0;
        let start = xp_dict_index_start(io.context, &mut buffer, &mut length);
        if start != XP_DICTIONARY_INDEX_OK {
            start
        } else {
            let mut scan = Scan::default();
            // SAFETY: start returned the native scan allocation, valid until
            // the sidecar closes. Yield only runs during this synchronous scan.
            let scratch = core::slice::from_raw_parts_mut(buffer, length);
            let status = engine::scan(
                &io.source,
                &io.sidecar,
                magic(syn),
                if syn { 4 } else { 8 },
                scratch,
                || {
                    if let Some(f) = yield_fn {
                        f(ctx);
                    }
                },
                &mut scan,
            );
            xp_dict_index_finish(io.context, status, &scan);
            if status == XP_DICTIONARY_SCAN_OK {
                XP_DICTIONARY_INDEX_OK
            } else {
                XP_DICTIONARY_INDEX_READ_ERROR
            }
        }
    }
}

#[inline(never)]
pub(super) unsafe fn index(io: State, build: bool, yield_fn: Yield, ctx: *mut c_void) -> u8 {
    let pass = |syn, write| sidecar(io.dictionary, syn, write, yield_fn, ctx);
    if !io.open {
        return if build {
            XP_DICTIONARY_INDEX_READ_ERROR
        } else {
            XP_DICTIONARY_INDEX_OK
        };
    }
    if pass(false, false) != 0 {
        if !build {
            return 1;
        }
        let status = pass(false, true);
        if status != XP_DICTIONARY_INDEX_OK {
            return status;
        }
    }
    if io.syn && pass(true, false) != 0 {
        if !build {
            return 1;
        }
        if pass(true, true) != XP_DICTIONARY_INDEX_OK {
            xp_dict_syn_error(io.dictionary);
        }
    }
    XP_DICTIONARY_INDEX_OK
}

use super::lookup::Lookup;
#[derive(Default)]
pub(super) struct Session {
    pub idx_size: u32,
    pub samples: u32,
    pub entries: u32,
    pub syn_size: u32,
    pub syn_samples: u32,
    syn_opened: bool,
    pub syn_failed: bool,
}
pub(super) unsafe fn session(io: &Lookup, state: &mut Session, synonyms: bool) -> bool {
    if !synonyms {
        if !io.open
            || !super::lookup::xp_dict_search_open_file(io.context, XP_DICTIONARY_SESSION_INDEX)
        {
            return false;
        }
        state.idx_size = io.files[0].size() as u32;
        if super::lookup::xp_dict_search_open_file(io.context, XP_DICTIONARY_SESSION_SAMPLES) {
            let h = engine::header(&io.files[1], magic(false), XP_DICTIONARY_SAMPLE_INTERVAL);
            if h.valid && h.source_size == state.idx_size {
                state.samples = h.samples;
                state.entries = h.entries;
            }
        }
        return true;
    }
    if state.syn_opened {
        return state.syn_size > 0;
    }
    state.syn_opened = true;
    if !io.synonyms {
        return false;
    }
    if !super::lookup::xp_dict_search_open_file(io.context, XP_DICTIONARY_SESSION_SYNONYMS) {
        state.syn_failed = true;
        return false;
    }
    state.syn_size = io.files[2].size() as u32;
    if super::lookup::xp_dict_search_open_file(io.context, XP_DICTIONARY_SESSION_SYNONYM_SAMPLES) {
        let h = engine::header(&io.files[3], magic(true), XP_DICTIONARY_SAMPLE_INTERVAL);
        if h.valid && h.source_size == state.syn_size {
            state.syn_samples = h.samples;
        }
    }
    if state.syn_samples == 0 {
        super::lookup::xp_dict_search_syn_error(io.context);
        state.syn_failed = true;
        state.syn_size = 0;
        super::lookup::xp_dict_search_close_file(io.context, XP_DICTIONARY_SESSION_SYNONYM_SAMPLES);
        super::lookup::xp_dict_search_close_file(io.context, XP_DICTIONARY_SESSION_SYNONYMS);
        return false;
    }
    true
}

#[repr(C)]
pub struct Append {
    context: *mut c_void,
    count: usize,
    entry_capacity: usize,
    capacity: usize,
    pub(super) bytes: usize,
    free: usize,
    largest: usize,
}

unsafe extern "C" {
    fn xp_dict_entry_allocate(ctx: *mut c_void, bytes: usize) -> bool;
    fn xp_dict_entry_finish(ctx: *mut c_void);
}

// A full list still accepts a duplicate without allocating.
pub(super) unsafe fn append(io: &Append, offset: u32, size: u32) -> u8 {
    for i in 0..io.count {
        let l = super::lookup::xp_dict_location(io.context, i);
        if l.offset == offset && l.size == size {
            return XP_DICTIONARY_APPEND_OK;
        }
    }
    if io.count >= io.entry_capacity {
        return XP_DICTIONARY_APPEND_FULL;
    }
    if io.bytes > io.capacity
        && (io.free < io.bytes.saturating_add(8192)
            || io.largest < io.bytes
            || !xp_dict_entry_allocate(io.context, io.bytes))
    {
        return XP_DICTIONARY_APPEND_LOW_MEMORY;
    }
    xp_dict_entry_finish(io.context);
    XP_DICTIONARY_APPEND_OK
}
