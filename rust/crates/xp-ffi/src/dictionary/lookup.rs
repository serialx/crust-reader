use super::{
    abi::*,
    bytes,
    engine::{self, Location, Search},
    lifecycle::{self, Append, Session},
    DataStorage, File, MaybeUninit, Request, SearchStorage,
};
use core::ffi::c_void;
#[repr(C)]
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
    pub(super) open_file: unsafe extern "C" fn(*mut c_void, u8) -> bool,
    pub(super) close_file: unsafe extern "C" fn(*mut c_void, u8),
    pub(super) syn_error: unsafe extern "C" fn(*mut c_void),
    seek_error: unsafe extern "C" fn(*mut c_void, bool, u32),
    prepare_append: unsafe extern "C" fn(*mut c_void, *const u8, Location, *mut Append),
    append_error: unsafe extern "C" fn(*mut c_void, u8, usize),
    clean: unsafe extern "C" fn(*mut c_void) -> *mut u8,
    trim: unsafe extern "C" fn(*mut c_void, usize, usize),
    reserve_variants: unsafe extern "C" fn(*mut c_void),
    variant: unsafe extern "C" fn(*mut c_void, usize, u8),
    view: unsafe extern "C" fn(*mut c_void, u8, usize) -> View,
    close: unsafe extern "C" fn(*mut c_void),
    title: unsafe extern "C" fn(*mut c_void, bool),
    location: unsafe extern "C" fn(*mut c_void, usize) -> Location,
    output: unsafe extern "C" fn(*mut c_void, u8, *const u8, usize) -> usize,
    heap: unsafe extern "C" fn() -> usize,
    diagnostic: unsafe extern "C" fn(*mut c_void, u8, u32, u32),
    drop: unsafe extern "C" fn(*mut c_void),
}
struct Probe<'a> {
    io: &'a Lookup,
    session: Session,
    low_memory: bool,
}
unsafe extern "C" fn append(ctx: *mut c_void, word: *const u8, location: Location) -> bool {
    let probe = &mut *ctx.cast::<Probe>();
    let io = probe.io;
    let mut data = MaybeUninit::uninit();
    (io.prepare_append)(io.context, word, location, data.as_mut_ptr());
    let status = lifecycle::xp_dictionary_append(data.as_ptr(), location.offset, location.size);
    if status == XP_DICTIONARY_APPEND_OK {
        return true;
    }
    probe.low_memory = status == XP_DICTIONARY_APPEND_LOW_MEMORY;
    (io.append_error)(io.context, status, data.assume_init_ref().bytes);
    false
}
unsafe extern "C" fn seek_error(ctx: *mut c_void, syn: bool, at: u32) {
    let io = (*ctx.cast::<Probe>()).io;
    (io.seek_error)(io.context, syn, at)
}
impl Probe<'_> {
    unsafe fn search(&mut self, word: &[u8], synonyms: bool) -> bool {
        let io = self.io;
        if synonyms && !lifecycle::session(io, &mut self.session, true) {
            return self.session.syn_failed;
        }
        let search = Search {
            idx: &io.files[0],
            qidx: &io.files[1],
            syn: &io.files[2],
            sidx: &io.files[3],
            idx_size: self.session.idx_size,
            samples: self.session.samples,
            entries: self.session.entries,
            syn_size: self.session.syn_size,
            syn_samples: self.session.syn_samples,
            word: io.word,
            context: core::ptr::from_mut(self).cast(),
            append,
            seek_error,
        };
        engine::xp_dictionary_search(&search, word.as_ptr(), word.len(), synonyms)
    }
}
impl Lookup {
    unsafe fn clean(&self) {
        let p = (self.clean)(self.context);
        let mut start = 0;
        let mut end = 0;
        engine::xp_dictionary_clean_bounds(p, self.word_bytes - 1, &mut start, &mut end);
        (self.trim)(self.context, start, end);
    }
    unsafe fn lower(&self) -> bool {
        let v = (self.view)(self.context, XP_DICTIONARY_VIEW_CLEANED, 0);
        let n = engine::xp_dictionary_lower(v.data.cast_mut(), v.len);
        if n == 0 {
            return false;
        }
        (self.trim)(self.context, 0, n);
        true
    }
    fn view(&self, kind: u8, index: usize) -> &[u8] {
        unsafe {
            let v = (self.view)(self.context, kind, index);
            bytes(v.data, v.len)
        }
    }
    fn title(&self, synonyms: bool) {
        unsafe { (self.title)(self.context, synonyms) }
    }
    fn log(&self, event: u8, a: u32, b: u32) {
        unsafe { (self.diagnostic)(self.context, event, a, b) }
    }
    fn output(&self, op: u8, data: &[u8]) {
        unsafe { (self.output)(self.context, op, data.as_ptr(), data.len()) };
    }
}
fn escaped_size(text: &[u8]) -> usize {
    xp_core::book_io::txt::escaped_size(text)
}
fn escape(io: &Lookup, text: &[u8]) {
    for b in text {
        io.output(
            XP_DICTIONARY_OUTPUT_APPEND,
            xp_core::book_io::txt::escape(*b).unwrap_or(core::slice::from_ref(b)),
        );
    }
}

#[inline(never)]
unsafe fn read(
    request: &Request,
    io: &Lookup,
    index: usize,
    append: bool,
    length: &mut usize,
) -> u8 {
    let mut storage = MaybeUninit::<DataStorage>::uninit();
    let mut data = MaybeUninit::uninit();
    ((*request.ops).definition)(
        request.dictionary,
        request.output,
        (io.location)(io.context, index),
        append,
        storage.as_mut_ptr(),
        data.as_mut_ptr(),
    );
    let data = data.assume_init_ref();
    let status = super::definition::xp_dictionary_definition(data);
    *length = (data.output_length)(data.context);
    (data.drop)(data.context);
    status
}
/// # Safety
/// Request borrows a live dictionary, terminated query and distinct native output
/// objects. The search resources remain in place until the matching drop.
#[no_mangle]
pub(crate) unsafe extern "C" fn xp_dictionary_lookup(request: *const Request) -> u8 {
    let request = &*request;
    let mut storage = MaybeUninit::<SearchStorage>::uninit();
    let mut io = MaybeUninit::uninit();
    ((*request.ops).lookup)(request, storage.as_mut_ptr(), io.as_mut_ptr());
    let io = io.assume_init_ref();
    let status = find(request, io);
    (io.drop)(io.context);
    status
}
unsafe fn find(request: &Request, io: &Lookup) -> u8 {
    let working = io
        .word_bytes
        .saturating_mul(5)
        .saturating_add(6 * io.string_size)
        .saturating_add(8192);
    if io.free < working || io.largest < io.word_bytes.saturating_mul(2) {
        io.log(XP_DICTIONARY_LOOKUP_EVENT_WORKING_SET, working as u32, 0);
        return XP_DICTIONARY_LOOKUP_LOW_MEMORY;
    }
    io.clean();
    if io.view(XP_DICTIONARY_VIEW_CLEANED, 0).is_empty() || !io.open {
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
    let mut lowered = false;
    loop {
        let query = io.view(XP_DICTIONARY_VIEW_CLEANED, 0);
        failed |= probe.search(query, false);

        if *io.count == 0 && !probe.low_memory && io.synonyms {
            failed |= probe.search(query, true);

            from_syn = *io.count != 0;
        }
        if probe.low_memory {
            break;
        }
        if *io.count > 0 {
            io.title(from_syn);
            break;
        }
        if lowered {
            // Stemming uses the original spelling, even after a lowercase retry.
            io.clean();
            break;
        }
        if !io.lower() {
            break;
        }
        lowered = true;
    }

    if *io.count == 0 && !probe.low_memory {
        (io.reserve_variants)(io.context);
        let query = io.view(XP_DICTIONARY_VIEW_CLEANED, 0);
        engine::xp_dictionary_stems(query.as_ptr(), query.len(), io.context, io.variant);
        let mut i = 0;
        loop {
            let word = io.view(XP_DICTIONARY_VIEW_VARIANT, i);
            if word.is_empty() {
                break;
            }
            failed |= probe.search(word, false);

            if probe.low_memory {
                break;
            }
            if *io.count > 0 {
                io.title(false);
                break;
            }
            i += 1;
        }
    }
    (io.close)(io.context);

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
        unsafe fn combine(request: &Request, io: &Lookup, count: usize) -> u8 {
            let entry_size = |i, separator: usize| {
                let head = io.view(XP_DICTIONARY_VIEW_HEADWORD, i);
                let label = if io.html {
                    9 + escaped_size(head)
                } else {
                    separator + 2 + head.len()
                };
                let raw = (io.location)(io.context, i).size as usize;
                label + raw.min(XP_DICTIONARY_MAX_DEFINITION_BYTES)
            };
            let mut reserve = 0;
            for i in 0..count {
                let size = entry_size(i, 2);
                if size <= XP_DICTIONARY_MAX_DEFINITION_BYTES - reserve {
                    reserve += size;
                }
            }
            if (io.heap)() < reserve + 8192 {
                io.log(XP_DICTIONARY_LOOKUP_EVENT_LOW_HEAP, reserve as u32, 0);
                return XP_DICTIONARY_LOOKUP_LOW_MEMORY;
            }
            let mut capacity = (io.output)(
                io.context,
                XP_DICTIONARY_OUTPUT_RESERVE,
                core::ptr::null(),
                reserve,
            );
            if capacity < reserve {
                return XP_DICTIONARY_LOOKUP_LOW_MEMORY;
            }
            let mut length = 0;
            for i in 0..count {
                let separator = if length == 0 { 0 } else { 2 };
                let required = length + entry_size(i, separator);
                if required > XP_DICTIONARY_MAX_DEFINITION_BYTES {
                    io.log(XP_DICTIONARY_LOOKUP_EVENT_SKIP_ENTRY, 0, 0);
                    continue;
                }
                if required > capacity {
                    let allocation = required.max(capacity.saturating_mul(2)).saturating_add(1);
                    if (io.heap)() < allocation.saturating_add(8192) {
                        io.log(XP_DICTIONARY_LOOKUP_EVENT_LOW_HEAP, required as u32, 0);
                        return XP_DICTIONARY_LOOKUP_LOW_MEMORY;
                    }
                    let grown = (io.output)(
                        io.context,
                        XP_DICTIONARY_OUTPUT_GROW,
                        core::ptr::null(),
                        required,
                    );
                    if grown < required {
                        return XP_DICTIONARY_LOOKUP_LOW_MEMORY;
                    }
                }
                if io.html {
                    io.output(XP_DICTIONARY_OUTPUT_APPEND, b"<h2>");
                    escape(io, io.view(XP_DICTIONARY_VIEW_HEADWORD, i));
                    io.output(XP_DICTIONARY_OUTPUT_APPEND, b"</h2>");
                } else {
                    if separator != 0 {
                        io.output(XP_DICTIONARY_OUTPUT_APPEND, b"\n\n");
                    }
                    io.output(XP_DICTIONARY_OUTPUT_APPEND, b"\x01");
                    io.output(
                        XP_DICTIONARY_OUTPUT_APPEND,
                        io.view(XP_DICTIONARY_VIEW_HEADWORD, i),
                    );
                    io.output(XP_DICTIONARY_OUTPUT_APPEND, b"\n");
                }
                let previous = length;
                let status = read(request, io, i, true, &mut length);
                if status != XP_DICTIONARY_LOOKUP_FOUND {
                    length = previous;
                    (io.output)(
                        io.context,
                        XP_DICTIONARY_OUTPUT_RESTORE,
                        core::ptr::null(),
                        length,
                    );
                    if !matches!(
                        status,
                        XP_DICTIONARY_LOOKUP_ENTRY_CAP | XP_DICTIONARY_LOOKUP_NOT_FOUND
                    ) {
                        return status;
                    }
                }
                capacity = (io.output)(
                    io.context,
                    XP_DICTIONARY_OUTPUT_CAPACITY,
                    core::ptr::null(),
                    0,
                );
            }
            if length != 0 {
                return XP_DICTIONARY_LOOKUP_FOUND;
            }
            read(request, io, 0, false, &mut length)
        }
        combine(request, io, *io.count)
    } else {
        read(request, io, 0, false, &mut 0)
    }
}
