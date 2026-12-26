// SAFETY(unsafe_code): Host-only C++ capacity probes supply the file descriptors and initialized scratch spans.
use super::{clean_bounds, scan, File, Scan};
use core::slice;

/// # Safety
/// Scratch is writable through buffer_bytes and disjoint from the output.
#[no_mangle]
unsafe extern "C" fn xp_dictionary_scan(
    src: &File,
    out: &File,
    magic: u32,
    suffix: u32,
    buffer: *mut u8,
    buffer_bytes: usize,
    result: &mut Scan,
) -> u8 {
    // SAFETY: the capacity probe owns the scratch bytes until scan returns.
    let scratch = unsafe { slice::from_raw_parts_mut(buffer, buffer_bytes) };
    scan(src, out, magic, suffix, scratch, || {}, result)
}

/// # Safety
/// Host oracle lends writable input and disjoint output offsets.
#[no_mangle]
unsafe extern "C" fn xp_dictionary_clean_bounds(
    data: *mut u8,
    len: usize,
    start: &mut usize,
    end: &mut usize,
) {
    // SAFETY: the caller lends its initialized word for this call.
    let word = unsafe { slice::from_raw_parts_mut(data, len) };
    (*start, *end) = clean_bounds(word);
}

// Compare the Rust plain-text path against the native vocabulary converter.
use xp_ui::dictionary::plain;

/// # Safety
/// The C++ parity probe lends the remaining bytes of its source string.
#[no_mangle]
unsafe extern "C" fn xp_dictionary_tag_start(data: *const u8, len: usize) -> bool {
    // SAFETY: the view is read-only and valid for this call.
    plain::tag_start(unsafe { super::super::bytes(data, len) })
}

/// # Safety
/// The source view ends at the caller's exclusive scan limit.
#[no_mangle]
unsafe extern "C" fn xp_dictionary_tag_end(data: *const u8, len: usize) -> usize {
    // SAFETY: the view is read-only and valid for this call.
    plain::tag_end(unsafe { super::super::bytes(data, len) }).unwrap_or(usize::MAX)
}

/// # Safety
/// The caller exclusively lends len initialized bytes for in-place conversion.
#[no_mangle]
unsafe extern "C" fn xp_dictionary_plain(data: *mut u8, len: usize, marker: u8) -> usize {
    if len == 0 {
        return 0;
    }
    // SAFETY: the native string remains exclusively borrowed until compaction returns.
    let text = unsafe { core::slice::from_raw_parts_mut(data, len) };
    plain::compact_marked(text, marker, |entity| {
        crate::book_policy::entity(entity).map(core::ffi::CStr::to_bytes)
    })
}

use super::super::zip;
use core::ffi::c_void;

#[repr(C)]
pub struct Table {
    context: *mut c_void,
    reserve: unsafe extern "C" fn(*mut c_void, usize) -> bool,
    push: unsafe extern "C" fn(*mut c_void, u32),
}
impl zip::Offsets for Table {
    fn reserve(&mut self, n: usize) -> bool {
        // SAFETY: the host owns this offset vector throughout parse.
        unsafe { (self.reserve)(self.context, n) }
    }
    fn push(&mut self, n: u32) {
        // SAFETY: parse reserved space before publishing offsets.
        unsafe { (self.push)(self.context, n) }
    }
}

#[no_mangle]
extern "C" fn xp_dictzip_parse(file: &File, info: &mut zip::Info, table: &Table) -> u8 {
    let mut loan = Table {
        context: table.context,
        reserve: table.reserve,
        push: table.push,
    };
    zip::parse(file, info, &mut loan)
        .err()
        .unwrap_or(super::XP_DICTIONARY_ZIP_OK)
}

#[no_mangle]
unsafe extern "C" fn xp_dictzip_refill(
    file: &File,
    remaining: &mut u32,
    failed: &mut bool,
    buffer: *mut u8,
    len: usize,
    data: &mut *const u8,
) -> usize {
    // SAFETY: the capacity probe lends this writable span until the next refill.
    let n = zip::refill(file, remaining, failed, unsafe {
        slice::from_raw_parts_mut(buffer, len)
    });
    if n != 0 {
        *data = buffer;
    }
    n
}

#[no_mangle]
unsafe extern "C" fn xp_dictionary_extract(zip: *const zip::Zip, offset: u32, size: u32) -> u8 {
    // SAFETY: the host fixture supplies distinct files and the paired array allocator.
    unsafe { zip::xp_dictionary_extract(zip, offset, size) }
}

// The direct C++ engine probes exercise the same owners as the reader.
// SAFETY: the probes supply live native containers and stationary storage
// for each synchronous call, including the optional scan callback.
use super::super::{definition, lifecycle, lookup, Query, State, View};

#[no_mangle]
unsafe extern "C" fn xp_dictionary_open(dictionary: *mut c_void, folder: View) -> bool {
    lifecycle::open(dictionary, folder)
}
#[no_mangle]
unsafe extern "C" fn xp_dictionary_index(
    state: State,
    build: bool,
    yield_fn: Option<unsafe extern "C" fn(*mut c_void)>,
    ctx: *mut c_void,
) -> u8 {
    lifecycle::index(state, build, yield_fn, ctx)
}
#[no_mangle]
unsafe extern "C" fn xp_dictionary_lookup(query: &Query) -> u8 {
    lookup::lookup(query)
}
#[no_mangle]
unsafe extern "C" fn xp_dictionary_append(io: &lifecycle::Append, offset: u32, size: u32) -> u8 {
    lifecycle::append(io, offset, size)
}
#[no_mangle]
unsafe extern "C" fn xp_dictionary_definition(io: &definition::Definition) -> u8 {
    definition::definition(io)
}
