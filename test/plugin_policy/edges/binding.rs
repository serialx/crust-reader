// SAFETY(unsafe_code): Only native fixtures construct the old plugin catalog callback sets.
use crate::{
    app::epub::events::{Append, Codec},
    hal::storage::ReadServices,
    plugin::{Span, Subscriber},
};
use core::{
    ffi::{c_char, c_void, CStr},
    mem::MaybeUninit,
};

#[repr(C, align(8))]
struct Storage([usize; 40]);
#[repr(C)]
pub(crate) struct Events {
    pub codec: Codec,
    pub append: Append,
    pub subscribers: unsafe extern "C" fn() -> *const Subscriber,
}
#[repr(C)]
pub(crate) struct Readme {
    start: unsafe extern "C" fn(*mut Storage, *const c_char, Span) -> *const ReadServices,
    done: unsafe extern "C" fn(*mut Storage, u32) -> *mut c_void,
    release: unsafe extern "C" fn(*mut Storage),
}
pub(crate) fn with_readme(path: &CStr, title: &[u8], limit: usize, open: impl FnOnce(*mut c_void)) {
    let ops = &super::PHYSICAL.readme;
    let mut storage = MaybeUninit::<Storage>::uninit();
    let title = crate::plugin::drain::catalog::device::span(title);
    // SAFETY: each fixture holds the path, title and native storage through release.
    let services = unsafe { (ops.start)(storage.as_mut_ptr(), path.as_ptr(), title) };
    // SAFETY: the services borrow the initialized slot for the synchronous read.
    let read = unsafe { crate::hal::storage::xp_hal_read_string(services, limit) };
    // SAFETY: the read is finished and the slot is still at its original address.
    let transfer = unsafe { (ops.done)(storage.as_mut_ptr(), read) };
    if !transfer.is_null() {
        open(transfer)
    }
    // SAFETY: the popup has taken the text or the read failed.
    unsafe { (ops.release)(storage.as_mut_ptr()) };
}
