//! Dictionary byte formats and streaming policy. Buffers and HAL handles are borrowed.
use core::{ffi::c_void, slice};
mod abi;
pub(crate) mod html;
mod zip;

#[repr(C)]
pub struct File {
    context: *mut c_void,
    read: unsafe extern "C" fn(*mut c_void, *mut u8, usize) -> i32,
    write: unsafe extern "C" fn(*mut c_void, *const u8, usize) -> usize,
    seek: unsafe extern "C" fn(*mut c_void, usize) -> bool,
    tell: unsafe extern "C" fn(*mut c_void) -> usize,
    size: unsafe extern "C" fn(*mut c_void) -> usize,
}
impl File {
    fn read(&self, out: &mut [u8]) -> i32 {
        unsafe { (self.read)(self.context, out.as_mut_ptr(), out.len()) }
    }
    fn write(&self, bytes: &[u8]) -> bool {
        unsafe { (self.write)(self.context, bytes.as_ptr(), bytes.len()) == bytes.len() }
    }
    fn seek(&self, at: usize) -> bool {
        unsafe { (self.seek)(self.context, at) }
    }
    fn tell(&self) -> usize {
        unsafe { (self.tell)(self.context) }
    }
    fn size(&self) -> usize {
        unsafe { (self.size)(self.context) }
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
use engine::Location;
pub(crate) use lifecycle::{xp_dictionary_index, xp_dictionary_open};
pub(crate) use lookup::xp_dictionary_lookup;

#[cfg(target_pointer_width = "32")]
type Storage<const N: usize> = [usize; N];
#[cfg(target_pointer_width = "64")]
type Storage<const N: usize> = [usize; abi::XP_DICTIONARY_HOST_WORDS];
type OpenStorage = Storage<{ abi::XP_DICTIONARY_OPEN_WORDS }>;
type IndexStorage = Storage<{ abi::XP_DICTIONARY_INDEX_WORDS }>;
type SearchStorage = Storage<{ abi::XP_DICTIONARY_SEARCH_WORDS }>;
type DataStorage = Storage<{ abi::XP_DICTIONARY_DATA_WORDS }>;

#[repr(C)]
struct Ops {
    open: unsafe extern "C" fn(*const Request, *mut OpenStorage, *mut lifecycle::Open),
    index: unsafe extern "C" fn(*mut c_void, bool, *mut IndexStorage, *mut lifecycle::Index),
    syn_error: unsafe extern "C" fn(*mut c_void),
    lookup: unsafe extern "C" fn(*const Request, *mut SearchStorage, *mut lookup::Lookup),
    definition: unsafe extern "C" fn(
        *mut c_void,
        *mut c_void,
        Location,
        bool,
        *mut DataStorage,
        *mut definition::Definition,
    ),
}
#[repr(C)]
pub(crate) struct Request {
    ops: *const Ops,
    dictionary: *mut c_void,
    text: lookup::View,
    output: *mut c_void,
    matched: *mut c_void,
    yield_fn: Option<unsafe extern "C" fn(*mut c_void)>,
    yield_ctx: *mut c_void,
    open: bool,
    syn: bool,
}
