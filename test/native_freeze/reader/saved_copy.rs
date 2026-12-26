// SAFETY(unsafe_code): Only the synchronous host fixture calls this module. The host
// provides the native widget loans and two fallible heap blocks until release.
use core::{
    ffi::{c_void, CStr},
    ptr,
};

unsafe extern "C" {
    fn trace_allocate(bytes: usize) -> *mut u8;
    fn trace_release(block: *mut u8);
    fn trace_window(widget: *const c_void, first: *mut i32) -> i32;
    fn trace_label(widget: *const c_void, index: u32) -> *const u8;
}

// The device's Dialog, copy and release with just the service lookups bound
// to this process. Keep the text indexing, lengths and cleanup verbatim.
include!("copy.inc");

#[no_mangle]
unsafe extern "C" fn trace_drop_copy(copy: *mut Dialog, reversed: bool) {
    if reversed {
        // Both allocations still belong to this call. Save both addresses
        // first so this fault changes only the order of the release events.
        let storage = (*copy).storage;
        trace_release(copy.cast());
        trace_release(storage.cast());
    } else {
        release(copy);
    }
}
