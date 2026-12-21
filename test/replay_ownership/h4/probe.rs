#![cfg_attr(target_os = "none", no_std)]
//! Native callers supply live handles and stable counters for the duration of each probe.
mod loans;
use core::ffi::c_void;
use core::ptr;
use loans::{Detached, Loan, Rows, Source, Use};

#[no_mangle]
unsafe extern "C" fn h4_visit(
    src: *const Source,
    visitor: Option<Use>,
    context: *mut c_void,
) -> bool {
    Source::visit(src, visitor, context)
}

#[no_mangle]
unsafe extern "C" fn h4_capture(src: *const Source, out: *mut Detached, repeat: bool) -> bool {
    Source::capture(src, out, repeat)
}

// The visitor supplies a whole writable row. Native delivery of a detached
// frame must expose the same scratch and no popup operation.
#[no_mangle]
unsafe extern "C" fn h4_paint(rows: *const Rows, dest: *mut u8, scratch: *mut u8) -> bool {
    (*rows).popup.is_none()
        && (*rows).scratch == scratch
        && ((*rows).paint)((*rows).owner, dest, 7, 1)
}

unsafe fn take_once(rows: *mut Detached) -> Loan {
    let loan = Loan::take(rows).expect("missing first transfer");
    // Check before Drop can call through a duplicated (and possibly stale) handle.
    let second = Loan::take(rows);
    assert!(second.is_none(), "duplicate transfer");
    loan
}

#[no_mangle]
unsafe extern "C" fn h4_failed_prepare(rows: *mut Detached, releases: *const u32) {
    let mut slot = Some(take_once(rows));
    assert!(!Loan::prepare(&mut slot));
    assert_eq!(*releases, 1, "release must precede return");
    assert!(slot.is_none());
    assert!(!Loan::prepare(&mut slot));
}

#[no_mangle]
unsafe extern "C" fn h4_read(rows: *mut Detached, pixels: *mut u8, repeat: bool) {
    let mut slot = Some(take_once(rows));
    assert!(Loan::prepare(&mut slot));
    let loan = slot.as_mut().unwrap();
    assert_eq!(loan.all_prepared(), repeat);
    #[cfg(x3)]
    assert_eq!(loan.plan_bytes(), if repeat { 24560 } else { 0 });
    let scratch = loan.scratch();
    assert_eq!(scratch, if repeat { pixels } else { ptr::null_mut() });
    if !scratch.is_null() {
        *scratch = 0;
    }
    assert_eq!(loan.band(7, 1), pixels.cast_const());
    assert_eq!(*pixels, 7);
    assert_eq!(loan.release_pixels(), repeat);
    if repeat {
        assert!(Loan::prepare(&mut slot));
        let mut loan = slot.unwrap();
        assert_eq!(loan.band(9, 1), pixels.cast_const());
        assert_eq!(*pixels, 9);
    }
}
