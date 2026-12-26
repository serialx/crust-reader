// SAFETY(unsafe_code): Host C++ probes lend nullable record pointers and checked byte spans.
use super::super::clippings_wire::{ack, upload};
use super::{abi, metadata, storage, with, Record};

// Only the C++ fixtures construct these. Non-empty spans must be readable to the
// end of the call. Text::bytes also rejects null and oversized nonempty spans.
#[repr(transparent)]
struct Span(abi::Text);
impl Span {
    fn bytes(&self) -> Option<&[u8]> {
        // SAFETY: the only constructor is the host C ABI described above.
        unsafe { self.0.bytes() }
    }
}

// Release C++ store adapter entry points for the host oracle.
// ABI pointers borrow valid caller storage for the duration of each call.
// No store reference or native handle is returned across this boundary.
#[no_mangle]
extern "C" fn xp_clippings_p18_load(path: Span, title: Span, author: Span, kind: Span) -> u8 {
    let (Some(path), Some(title), Some(author), Some(kind)) =
        (path.bytes(), title.bytes(), author.bytes(), kind.bytes())
    else {
        return 0;
    };
    with(|store| store.load(path, title, author, kind)).unwrap_or(false) as u8
}
#[no_mangle]
extern "C" fn xp_clippings_p18_unload() {
    with(|store| store.unload());
}
#[no_mangle]
extern "C" fn xp_clippings_p18_count() -> u32 {
    metadata(|store| store.count() as u32).unwrap_or(0)
}
#[no_mangle]
extern "C" fn xp_clippings_p18_copy_row(index: u32, output: Option<&mut Record>) -> u8 {
    let Some(output) = output else {
        return 0;
    };
    metadata(|store| store.row(index as usize).copied())
        .flatten()
        .is_some_and(|row| {
            *output = row;
            true
        }) as u8
}
#[no_mangle]
unsafe extern "C" fn xp_clippings_p18_read_text(
    index: u32,
    output: *mut u8,
    capacity: u32,
    length: Option<&mut u32>,
) -> u8 {
    let Some(length) = length else {
        return 0;
    };
    *length = 0;
    if capacity as usize > isize::MAX as usize || (capacity != 0 && output.is_null()) {
        return 0;
    }
    let output = if capacity == 0 {
        &mut []
    } else {
        // SAFETY: the host lends an exclusive, capacity-sized output buffer.
        unsafe { core::slice::from_raw_parts_mut(output, capacity as usize) }
    };
    storage(|store| store.read_into(index as usize, output))
        .flatten()
        .is_some_and(|count| {
            *length = count as u32;
            true
        }) as u8
}
#[no_mangle]
extern "C" fn xp_clippings_p18_prepare_sync() -> u8 {
    with(|store| store.prepare_sync()).unwrap_or(false) as u8
}
#[no_mangle]
extern "C" fn xp_clippings_p18_finish_uploads() -> u8 {
    with(|store| store.finish_uploads()).unwrap_or(false) as u8
}
#[no_mangle]
extern "C" fn xp_clippings_p18_apply_remote(
    record: Option<&Record>,
    text: Span,
    deleted: u8,
) -> u8 {
    let (Some(record), Some(text)) = (record, text.bytes()) else {
        return 0;
    };
    with(|store| store.apply_remote(*record, text, deleted != 0)).unwrap_or(false) as u8
}
#[no_mangle]
extern "C" fn xp_clippings_p18_next_deletion(
    offset: Option<&mut u32>,
    output: Option<&mut [u8; 65]>,
) -> u8 {
    let (Some(offset), Some(output)) = (offset, output) else {
        return 0;
    };
    output[0] = 0;
    storage(|store| store.next_deletion(offset, output)).unwrap_or(false) as u8
}
#[no_mangle]
extern "C" fn xp_clippings_p18_finish_deletions() -> u8 {
    storage(|store| store.finish_deletions()).unwrap_or(false) as u8
}
#[no_mangle]
extern "C" fn xp_clippings_p17_p18_move_book(from: Span, to: Span) -> u8 {
    let (Some(from), Some(to)) = (from.bytes(), to.bytes()) else {
        return 0;
    };
    storage(|store| store.move_book_with_state(from, to)).unwrap_or(false) as u8
}
#[no_mangle]
unsafe extern "C" fn xp_clipping_json_upload(
    output: *mut u8,
    capacity: usize,
    row: &Record,
    text: Span,
    deleted: bool,
) -> usize {
    let Some(text) = text.bytes() else {
        return 0;
    };
    // SAFETY: the host fixture lends disjoint text and output spans for the call.
    let output = unsafe { core::slice::from_raw_parts_mut(output, capacity) };
    upload(output, row, text, deleted)
}
#[no_mangle]
extern "C" fn xp_clipping_json_ack(input: Span, uploading: bool) -> bool {
    input.bytes().is_some_and(|bytes| ack(bytes, uploading))
}

pub(super) fn move_book(from: &[u8], to: &[u8]) -> bool {
    extern "C" {
        fn xp_test_web_move(from: *const u8, len: usize, to: *const u8, size: usize) -> bool;
    }
    // SAFETY: the scripted host store borrows both paths only for this call.
    unsafe { xp_test_web_move(from.as_ptr(), from.len(), to.as_ptr(), to.len()) }
}
