use super::{
    abi::*,
    engine::{self, Scan},
    registry::{self, Registry},
    File, IndexStorage, MaybeUninit, OpenStorage, Request,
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
    exists: unsafe extern "C" fn(*mut c_void, u8) -> bool,
    ifo: unsafe extern "C" fn(*mut c_void, *mut File) -> bool,
    close_ifo: unsafe extern "C" fn(*mut c_void),
    length: unsafe extern "C" fn(*mut c_void) -> usize,
    allocate: unsafe extern "C" fn(*mut c_void) -> bool,
    finish: unsafe extern "C" fn(*mut c_void),
    diagnostic: unsafe extern "C" fn(*mut c_void, u8, usize),
    drop: unsafe extern "C" fn(*mut c_void),
}
/// # Safety
/// Request borrows a live dictionary and folder. Native storage remains in place
/// until the matching destructor has released the handles and temporary path.
#[no_mangle]
pub(crate) unsafe extern "C" fn xp_dictionary_open(request: *const Request) -> bool {
    let request = &*request;
    let mut storage = MaybeUninit::<OpenStorage>::uninit();
    let mut io = MaybeUninit::uninit();
    ((*request.ops).open)(request, storage.as_mut_ptr(), io.as_mut_ptr());
    let io = io.assume_init_ref();
    let opened = open(io, request);
    (io.drop)(io.context);
    opened
}
unsafe fn open(io: &Open, request: &Request) -> bool {
    *io.syn = false;
    *io.html = false;
    if !registry::xp_dictionary_registry(&io.registry, request.text.data, request.text.len, false) {
        (io.diagnostic)(io.context, XP_DICTIONARY_OPEN_EVENT_MISSING_FOLDER, 0);
        return false;
    }
    if !(io.exists)(io.context, XP_DICTIONARY_EXISTS_INDEX) {
        (io.diagnostic)(io.context, XP_DICTIONARY_OPEN_EVENT_MISSING_INDEX, 0);
        return false;
    }
    *io.plain = (io.exists)(io.context, XP_DICTIONARY_EXISTS_PLAIN);
    if !*io.plain && !(io.exists)(io.context, XP_DICTIONARY_EXISTS_COMPRESSED) {
        (io.diagnostic)(io.context, XP_DICTIONARY_OPEN_EVENT_MISSING_DATA, 0);
        return false;
    }
    let mut file = MaybeUninit::uninit();
    let facts = if (io.ifo)(io.context, file.as_mut_ptr()) {
        let facts = engine::xp_dictionary_ifo(file.assume_init_ref());
        (io.close_ifo)(io.context);
        facts
    } else {
        0
    };
    *io.inline_types = facts & XP_DICTIONARY_IFO_INLINE != 0;
    if facts & XP_DICTIONARY_IFO_OFFSETS64 != 0 {
        (io.diagnostic)(io.context, XP_DICTIONARY_OPEN_EVENT_OFFSETS64, 0);
        return false;
    }
    let n = (io.length)(io.context);
    if n > XP_DICTIONARY_PATH_BYTES - XP_DICTIONARY_LONGEST_SUFFIX_BYTES - 1 {
        (io.diagnostic)(io.context, XP_DICTIONARY_OPEN_EVENT_PATH_LENGTH, n);
        return false;
    }
    *io.syn = (io.exists)(io.context, XP_DICTIONARY_EXISTS_SYNONYMS);
    *io.html = facts & XP_DICTIONARY_IFO_HTML != 0;
    if !(io.allocate)(io.context) {
        (io.diagnostic)(io.context, XP_DICTIONARY_OPEN_EVENT_ALLOCATION, 0);
        return false;
    }
    (io.finish)(io.context);
    true
}

#[repr(C)]
pub struct Index {
    context: *mut c_void,
    source: File,
    sidecar: File,
    open_source: unsafe extern "C" fn(*mut c_void) -> bool,
    open_sidecar: unsafe extern "C" fn(*mut c_void) -> bool,
    start: unsafe extern "C" fn(*mut c_void, *mut *mut u8, *mut usize) -> u8,
    finish: unsafe extern "C" fn(*mut c_void, u8, *const Scan),
    drop: unsafe extern "C" fn(*mut c_void),
}
pub(super) fn magic(syn: bool) -> u32 {
    if syn {
        u32::from_le_bytes(*b"SIDX")
    } else {
        u32::from_le_bytes(*b"QIDX")
    }
}

#[inline(never)]
unsafe fn sidecar(request: &Request, syn: bool, build: bool) -> u8 {
    let mut storage = MaybeUninit::<IndexStorage>::uninit();
    let mut io = MaybeUninit::uninit();
    ((*request.ops).index)(
        request.dictionary,
        syn,
        storage.as_mut_ptr(),
        io.as_mut_ptr(),
    );
    let io = io.assume_init_ref();
    let status = if !(io.open_source)(io.context) {
        if build {
            XP_DICTIONARY_INDEX_READ_ERROR
        } else {
            0
        }
    } else if !build {
        let size = io.source.size() as u32;
        if !(io.open_sidecar)(io.context) {
            1
        } else {
            let h = engine::header(&io.sidecar, magic(syn), XP_DICTIONARY_SAMPLE_INTERVAL);
            u8::from(!h.valid || h.source_size != size)
        }
    } else {
        let mut buffer = core::ptr::null_mut();
        let mut length = 0;
        let start = (io.start)(io.context, &mut buffer, &mut length);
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
                    if let Some(f) = request.yield_fn {
                        f(request.yield_ctx);
                    }
                },
                &mut scan,
            );
            (io.finish)(io.context, status, &scan);
            if status == XP_DICTIONARY_SCAN_OK {
                XP_DICTIONARY_INDEX_OK
            } else {
                XP_DICTIONARY_INDEX_READ_ERROR
            }
        }
    };
    (io.drop)(io.context);
    status
}

/// # Safety
/// The dictionary and optional watchdog yield context stay live for both passes.
#[no_mangle]
pub(crate) unsafe extern "C" fn xp_dictionary_index(request: *const Request, build: bool) -> u8 {
    let io = &*request;
    if !io.open {
        return if build {
            XP_DICTIONARY_INDEX_READ_ERROR
        } else {
            XP_DICTIONARY_INDEX_OK
        };
    }
    if sidecar(io, false, false) != 0 {
        if !build {
            return 1;
        }
        let status = sidecar(io, false, true);
        if status != XP_DICTIONARY_INDEX_OK {
            return status;
        }
    }
    if io.syn && sidecar(io, true, false) != 0 {
        if !build {
            return 1;
        }
        if sidecar(io, true, true) != XP_DICTIONARY_INDEX_OK {
            ((*io.ops).syn_error)(io.dictionary);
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
        if !io.open || !(io.open_file)(io.context, XP_DICTIONARY_SESSION_INDEX) {
            return false;
        }
        state.idx_size = io.files[0].size() as u32;
        if (io.open_file)(io.context, XP_DICTIONARY_SESSION_SAMPLES) {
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
    if !(io.open_file)(io.context, XP_DICTIONARY_SESSION_SYNONYMS) {
        state.syn_failed = true;
        return false;
    }
    state.syn_size = io.files[2].size() as u32;
    if (io.open_file)(io.context, XP_DICTIONARY_SESSION_SYNONYM_SAMPLES) {
        let h = engine::header(&io.files[3], magic(true), XP_DICTIONARY_SAMPLE_INTERVAL);
        if h.valid && h.source_size == state.syn_size {
            state.syn_samples = h.samples;
        }
    }
    if state.syn_samples == 0 {
        (io.syn_error)(io.context);
        state.syn_failed = true;
        state.syn_size = 0;
        (io.close_file)(io.context, XP_DICTIONARY_SESSION_SYNONYM_SAMPLES);
        (io.close_file)(io.context, XP_DICTIONARY_SESSION_SYNONYMS);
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
    location: unsafe extern "C" fn(*mut c_void, usize) -> super::engine::Location,
    allocate: unsafe extern "C" fn(*mut c_void, usize) -> bool,
    finish: unsafe extern "C" fn(*mut c_void),
}
/// # Safety
/// Callbacks borrow the entry list and one terminated headword; no borrowed storage is retained.
#[no_mangle]
pub unsafe extern "C" fn xp_dictionary_append(io: *const Append, offset: u32, size: u32) -> u8 {
    let io = &*io;
    for i in 0..io.count {
        let l = (io.location)(io.context, i);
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
            || !(io.allocate)(io.context, io.bytes))
    {
        return XP_DICTIONARY_APPEND_LOW_MEMORY;
    }
    (io.finish)(io.context);
    XP_DICTIONARY_APPEND_OK
}
