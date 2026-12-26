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

use super::{wire, xp_store_read, Bytes, JsonOps};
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

pub(super) enum ReadError {
    Empty,
    Parse(u32),
}

/// The document slot stays live until the caller closes a successful input.
pub(super) unsafe fn input(
    path: &CStr,
    doc: *mut c_void,
    storage: &mut MaybeUninit<wire::Storage>,
    ops: &mut MaybeUninit<JsonOps>,
) -> Result<(), ReadError> {
    let raw = xp_store_read(path.as_ptr(), doc);
    if raw.len == 0 {
        return Err(ReadError::Empty);
    }
    match wire::xp_store_input(storage.as_mut_ptr(), path.as_ptr(), raw, ops.as_mut_ptr()) {
        0 => Ok(()),
        code => Err(ReadError::Parse(code)),
    }
}
