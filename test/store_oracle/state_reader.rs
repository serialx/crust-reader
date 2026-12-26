// SAFETY(unsafe_code): Only the disposable host links the shipping document callback.
use crate::settings::{self as records, wire::OutputSink, PersistOps, State};
use core::{mem::MaybeUninit, ptr};

#[repr(C)]
struct XpEpubLeaves {
    store_document: unsafe extern "C" fn(
        u8,
        *mut core::ffi::c_void,
        *mut OutputSink,
        *mut PersistOps,
        *mut State,
    ),
}

mod log {
    unsafe extern "C" {
        safe fn oracle_reader_error();
    }
    pub(super) fn with_tail(
        _: &super::XpEpubLeaves,
        level: u8,
        tag: &[u8],
        message: core::fmt::Arguments<'_>,
        tail: &[&[u8]],
    ) {
        assert!(level == 1 && tag == b"PERSIST" && message.as_str() == Some("Failed to write "));
        assert!(tail == [b"/.crosspoint/state.json".as_slice()]);
        oracle_reader_error();
    }
}

#[no_mangle]
unsafe extern "C" fn oracle_reader_save(leaves: &XpEpubLeaves) {
    // SAFETY: The callback lends stack storage only for this call.
    unsafe { save_state(leaves) }
}
