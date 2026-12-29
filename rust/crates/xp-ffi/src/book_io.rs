//! Book adapter ABI. All callback buffers are borrowed for one call.
#[path = "book_io/xtc.rs"]
pub(crate) mod xtc;
use core::{ffi::c_void, slice};
use xp_core::book_io::txt;

unsafe fn bytes<'a>(data: *const u8, len: usize) -> Option<&'a [u8]> {
    if len > isize::MAX as usize || (len != 0 && data.is_null()) {
        return None;
    }
    Some(if len == 0 {
        &[]
    } else {
        slice::from_raw_parts(data, len)
    })
}

/// # Safety
/// Nonempty text is readable for len bytes and unchanged during the call.
#[cfg(not(crust_shipping))]
#[no_mangle]
pub unsafe extern "C" fn xp_book_txt_escaped_size(text: *const u8, len: usize) -> usize {
    bytes(text, len).map_or(0, txt::escaped_size)
}

/// # Safety
/// Nonempty title and tag are readable for their lengths. Input and output each
/// point to 8192 initialized writable bytes, disjoint from all other buffers.
/// Callbacks obey the same contract as txt::stream; no pointers are retained.
#[no_mangle]
pub unsafe extern "C" fn xp_book_txt_stream(
    title: *const u8,
    title_len: usize,
    tag: *const u8,
    tag_len: usize,
    input: *mut u8,
    output: *mut u8,
    context: *mut c_void,
    read: Option<txt::Read>,
    write: Option<txt::Write>,
) -> i32 {
    let (Some(title), Some(tag), Some(read), Some(write)) =
        (bytes(title, title_len), bytes(tag, tag_len), read, write)
    else {
        return -1;
    };
    if input.is_null() || output.is_null() {
        return -1;
    }
    txt::stream(
        title,
        tag,
        &mut *input.cast(),
        &mut *output.cast(),
        context,
        read,
        write,
    )
}

/// # Safety
/// Text is readable for len bytes. Emit borrows each fragment for its call only,
/// does not modify text or reenter, and context remains valid for the whole call.
#[no_mangle]
pub unsafe extern "C" fn xp_book_txt_escape(
    text: *const u8,
    len: usize,
    context: *mut c_void,
    emit: Option<unsafe extern "C" fn(*mut c_void, *const u8, usize)>,
) {
    let (Some(text), Some(emit)) = (bytes(text, len), emit) else {
        return;
    };
    for byte in text {
        let fragment = txt::escape(*byte).unwrap_or_else(|| slice::from_ref(byte));
        emit(context, fragment.as_ptr(), fragment.len());
    }
}

use xp_core::book_io::key;
/// # Safety
/// Key is readable for len bytes; services is an initialized callback table and
/// obeys key::write's contract. Status 2 means crypto failed; all others except 0
/// are silent failures or errors already diagnosed by the storage leaf.
#[no_mangle]
pub unsafe extern "C" fn xp_book_key_write(
    key: *const u8,
    len: usize,
    expires: i64,
    services: *const key::Services,
) -> i32 {
    if !matches!(len, 16 | 32) {
        return 1;
    }
    let (Some(key), Some(services)) = (bytes(key, len), services.as_ref()) else {
        return 1;
    };
    key::write(key, expires, services)
}
/// # Safety
/// Key points to 32 writable bytes; expiry is writable and disjoint.
/// Services obey key::read's contract; result -1 means authentication failed.
#[no_mangle]
pub unsafe extern "C" fn xp_book_key_read(
    key: *mut u8,
    expires: *mut i64,
    services: *const key::Services,
) -> i32 {
    let Some(services) = services.as_ref() else {
        return 0;
    };
    if key.is_null() || expires.is_null() {
        return 0;
    }
    key::read(key, expires, services)
}

use xp_core::book::residual::Span;
use xp_core::book_io::{zip_index, zip_read};
/// # Safety
/// Services obey zip_read::memory's callback contract; optional size is writable.
#[no_mangle]
pub unsafe extern "C" fn xp_book_zip_memory(
    io: *const zip_read::Services,
    index: *const zip_index::Services,
    target: Span,
    last: Span,
    trailing_nul: bool,
    size: *mut usize,
) -> *mut u8 {
    let Some(io) = io.as_ref() else {
        return core::ptr::null_mut();
    };
    let Some(index) = index.as_ref() else {
        return core::ptr::null_mut();
    };
    let Some(entry) = zip_read::prepare(index, target, last) else {
        return core::ptr::null_mut();
    };
    zip_read::memory(
        io,
        entry.method,
        entry.compressed_size,
        entry.uncompressed_size,
        trailing_nul,
        size,
    )
}
/// # Safety
/// Services obey zip_read::stream's callback contract.
#[no_mangle]
pub unsafe extern "C" fn xp_book_zip_stream(
    io: *const zip_read::Services,
    index: *const zip_index::Services,
    target: Span,
    last: Span,
    chunk: usize,
    early_stop: bool,
) -> bool {
    let Some(io) = io.as_ref() else {
        return false;
    };
    let Some(index) = index.as_ref() else {
        return false;
    };
    let Some(entry) = zip_read::prepare(index, target, last) else {
        return false;
    };
    zip_read::stream(
        io,
        entry.method,
        entry.compressed_size,
        entry.uncompressed_size,
        chunk,
        early_stop,
    )
}

/// # Safety
/// Control obeys txt::build_cache's contract and context is valid through return.
#[no_mangle]
pub unsafe extern "C" fn xp_book_txt_build(
    context: *mut c_void,
    control: Option<txt::CacheControl>,
) -> u32 {
    control.map_or(3, |control| txt::build_cache(context, control))
}
/// # Safety
/// Candidate obeys txt::find_cover's contract.
#[no_mangle]
pub unsafe extern "C" fn xp_book_txt_find_cover(
    context: *mut c_void,
    candidate: Option<unsafe extern "C" fn(*mut c_void, *const u8, *const u8) -> bool>,
) {
    if let Some(candidate) = candidate {
        txt::find_cover(context, candidate);
    }
}

#[no_mangle]
pub extern "C" fn xp_book_ascii_space(byte: u8) -> bool {
    matches!(byte, b' ' | b'\t' | b'\n' | b'\r' | b'\x0c')
}
/// # Safety
/// Data borrows len bytes; start and end are disjoint writable size_t objects.
#[no_mangle]
pub unsafe extern "C" fn xp_book_ascii_trim(
    data: *const u8,
    len: usize,
    start: *mut usize,
    end: *mut usize,
) {
    let Some(data) = bytes(data, len) else {
        return;
    };
    let mut a = 0;
    let mut b = len;
    while a < b && xp_book_ascii_space(data[a]) {
        a += 1;
    }
    while b > a && xp_book_ascii_space(data[b - 1]) {
        b -= 1;
    }
    start.write(a);
    end.write(b);
}
/// # Safety
/// Name is null or a readable NUL-terminated string; the returned pointer aliases it.
#[no_mangle]
pub unsafe extern "C" fn xp_book_xml_local(name: *const u8) -> *const u8 {
    if name.is_null() {
        return c"".as_ptr().cast();
    }
    let text = core::ffi::CStr::from_ptr(name.cast()).to_bytes();
    name.add(text.iter().position(|b| *b == b':').map_or(0, |i| i + 1))
}
/// # Safety
/// Data is readable through the first invalid continuation, or the complete
/// character (at most four bytes). Consumed is disjoint writable size_t storage.
#[no_mangle]
pub unsafe extern "C" fn xp_book_utf8_next(data: *const u8, consumed: *mut usize) -> u32 {
    let lead = *data;
    let expected = match lead {
        0xc0..=0xdf => 2,
        0xe0..=0xef => 3,
        0xf0..=0xf7 => 4,
        _ => 1,
    };
    let mut available = 1;
    while available < expected {
        let byte = *data.add(available);
        available += 1;
        if byte & 0xc0 != 0x80 {
            break;
        }
    }
    let mut position = 0;
    let cp =
        xp_core::utf8::next(slice::from_raw_parts(data, available), &mut position).unwrap_or(0);
    consumed.write(position);
    cp
}
/// # Safety
/// Clock borrows context and returns the trusted monotonic time; it is called
/// only for records carrying an expiry, preserving the original gate order.
#[no_mangle]
pub unsafe extern "C" fn xp_book_loan(
    expires: i64,
    context: *mut c_void,
    clock: unsafe extern "C" fn(*mut c_void) -> i64,
) -> u32 {
    // SAFETY: the caller lends the clock and its context for this check.
    loan(expires, || clock(context))
}

pub(crate) fn loan(expires: i64, clock: impl FnOnce() -> i64) -> u32 {
    if expires == 0 {
        return 0;
    }
    let now = clock();
    if now == 0 {
        1
    } else if now > expires {
        2
    } else {
        0
    }
}
/// # Safety
/// IO obeys txt::validate's contract; tag borrows len readable bytes.
#[no_mangle]
pub unsafe extern "C" fn xp_book_txt_validate(
    io: *const txt::FileServices,
    cached: usize,
    tag: *const u8,
    len: usize,
) -> bool {
    let (Some(io), Some(tag)) = (io.as_ref(), bytes(tag, len)) else {
        return false;
    };
    txt::validate(io, cached, tag)
}
/// # Safety
/// IO obeys txt::convert's contract.
#[no_mangle]
pub unsafe extern "C" fn xp_book_txt_convert(
    io: *const txt::FileServices,
    kind: u32,
    height: i32,
) -> bool {
    io.as_ref().is_some_and(|io| txt::convert(io, kind, height))
}
