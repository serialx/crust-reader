//! Dictionary byte formats and streaming policy. Buffers and HAL handles are borrowed.
use core::{ffi::c_void, slice};
mod abi;
pub(crate) mod html;
mod zip;

#[repr(C)]
pub struct File {
    context: *mut c_void,
}

unsafe extern "C" {
    fn xp_dict_file_read(file: *mut c_void, out: *mut u8, length: usize) -> i32;
    fn xp_dict_file_write(file: *mut c_void, bytes: *const u8, length: usize) -> usize;
    fn xp_dict_file_seek(file: *mut c_void, offset: usize) -> bool;
    fn xp_dict_file_position(file: *mut c_void) -> usize;
    fn xp_dict_file_size(file: *mut c_void) -> usize;
}

// SAFETY: a File only comes from an active native placement. No operation
// retains the slice or the handle. Reads and writes use the slice length.
impl File {
    fn read(&self, out: &mut [u8]) -> i32 {
        unsafe { xp_dict_file_read(self.context, out.as_mut_ptr(), out.len()) }
    }
    fn write(&self, bytes: &[u8]) -> bool {
        unsafe { xp_dict_file_write(self.context, bytes.as_ptr(), bytes.len()) == bytes.len() }
    }
    fn seek(&self, at: usize) -> bool {
        unsafe { xp_dict_file_seek(self.context, at) }
    }
    fn tell(&self) -> usize {
        unsafe { xp_dict_file_position(self.context) }
    }
    fn size(&self) -> usize {
        unsafe { xp_dict_file_size(self.context) }
    }
    fn byte(&self) -> Option<u8> {
        let mut b = [0];
        (self.read(&mut b) == 1).then_some(b[0])
    }
    fn le16(&self) -> Option<u16> {
        let mut b = [0; 2];
        (self.read(&mut b) == 2).then_some(u16::from_le_bytes(b))
    }
}
unsafe fn bytes<'a>(p: *const u8, n: usize) -> &'a [u8] {
    if n == 0 {
        &[]
    } else {
        slice::from_raw_parts(p, n)
    }
}

mod definition;
mod engine;
mod lifecycle;
mod lookup;
pub(crate) mod registry;

use core::mem::MaybeUninit;
use lookup::View;

#[cfg(target_pointer_width = "32")]
type Storage<const N: usize> = [usize; N];
#[cfg(target_pointer_width = "64")]
type Storage<const N: usize> = [usize; abi::XP_DICTIONARY_HOST_WORDS];
type OpenStorage = Storage<{ abi::XP_DICTIONARY_OPEN_WORDS }>;
type IndexStorage = Storage<{ abi::XP_DICTIONARY_INDEX_WORDS }>;
type SearchStorage = Storage<{ abi::XP_DICTIONARY_SEARCH_WORDS }>;
type DataStorage = Storage<{ abi::XP_DICTIONARY_DATA_WORDS }>;

#[repr(C)]
struct Query {
    dictionary: *mut c_void,
    text: View,
    output: *mut c_void,
    matched: *mut c_void,
}

#[repr(C)]
struct State {
    dictionary: *mut c_void,
    open: bool,
    syn: bool,
}

unsafe extern "C" {
    fn xp_reader_folder(owner: *mut c_void, dict: *mut *mut c_void) -> View;
    fn xp_reader_index(owner: *mut c_void) -> State;
    fn xp_reader_yield(ctx: *mut c_void);
    fn xp_reader_query(owner: *mut c_void) -> Query;
    fn xp_reader_payload(
        payload: *mut c_void,
        slot: u8,
        owner: *mut c_void,
        word: crate::app::abi::Text,
    ) -> Query;
}

/// The selection session keeps the placed lookup alive through each call.
/// Nothing borrows the query across a page release or a payload transfer.
pub(crate) unsafe fn open(owner: *mut c_void) -> bool {
    let mut dict = core::ptr::null_mut();
    let folder = xp_reader_folder(owner, &mut dict);
    lifecycle::open(dict, folder)
}

pub(crate) unsafe fn index(owner: *mut c_void, build: bool) -> u8 {
    lifecycle::index(
        xp_reader_index(owner),
        build,
        Some(xp_reader_yield),
        core::ptr::null_mut(),
    )
}

pub(crate) unsafe fn find(owner: *mut c_void) -> u8 {
    lookup::lookup(&xp_reader_query(owner))
}

/// The caller holds the inactive payload slot until this synchronous lookup ends.
pub(crate) unsafe fn nested(
    payload: *mut c_void,
    slot: u8,
    owner: *mut c_void,
    word: crate::app::abi::Text,
) -> u8 {
    lookup::lookup(&xp_reader_payload(payload, slot, owner, word))
}
