// SAFETY(unsafe_code): Native Arduino String must be constructed and destroyed at its final address.
use super::{xp_store_destroy, xp_store_init};
use core::{ffi::c_void, mem::MaybeUninit};

struct Document(MaybeUninit<[usize; 8]>);

impl Drop for Document {
    fn drop(&mut self) {
        // SAFETY: with constructs the only instance before lending its contents.
        unsafe { xp_store_destroy(self.0.as_mut_ptr().cast()) }
    }
}

/// Pin the storage locally. Neither the pointer nor its contents may be retained.
/// PersistableStore.cpp checks the slot against the platform String layout.
pub(super) fn with<T>(f: impl FnOnce(*mut c_void) -> T) -> T {
    let mut doc = Document(MaybeUninit::uninit());
    let p = doc.0.as_mut_ptr().cast();
    // SAFETY: the aligned slot belongs to this call through Document::drop.
    unsafe { xp_store_init(p) }
    f(p)
}

use super::{read_document, wire, Bytes, JsonOps};
use core::ffi::CStr;

pub(super) fn bytes(s: &[u8]) -> Bytes {
    Bytes {
        data: s.as_ptr(),
        len: s.len(),
    }
}
// ABI inputs are borrowed for the call. Empty spans may be null.
pub(super) unsafe fn slice<'a>(b: Bytes) -> &'a [u8] {
    if b.len == 0 {
        &[]
    } else {
        core::slice::from_raw_parts(b.data, b.len)
    }
}

/// The caller pins the initialized String and holds the file lock through
/// this call. The closure owns its result before the parser scratch expires.
pub(super) unsafe fn read<T>(
    path: &CStr,
    doc: *mut c_void,
    parse: impl FnOnce(&JsonOps) -> Option<T>,
) -> Option<T> {
    let mut storage = MaybeUninit::uninit();
    let mut ops = MaybeUninit::uninit();
    if !read_document(path.as_ptr(), doc, storage.as_mut_ptr(), ops.as_mut_ptr()) {
        return None;
    }
    let result = parse(ops.assume_init_ref());
    wire::xp_store_input_close(storage.as_mut_ptr());
    result
}
