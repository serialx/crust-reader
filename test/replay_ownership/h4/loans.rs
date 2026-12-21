//! Host views of PresentationSource.h. DetachedRows and PopupRequest stay native.
use core::ffi::c_void;
use core::mem::{align_of, offset_of, size_of};
use core::ptr;

type Raw = *mut c_void;
#[repr(C)]
pub struct Detached {
    _opaque: [u8; 0],
}
#[repr(C)]
pub struct Request {
    _opaque: [u8; 0],
}

pub type Use = unsafe extern "C" fn(Raw, *mut Rows);
type Replay = unsafe extern "C" fn(Raw, Option<Use>, Raw, *mut Detached, bool) -> bool;

#[repr(C)]
pub struct Source {
    owner: Raw,
    replay: Replay,
}

#[repr(C)]
pub struct Rows {
    pub owner: Raw,
    pub paint: unsafe extern "C" fn(Raw, *mut u8, i32, i32) -> bool,
    pub popup: Option<unsafe extern "C" fn(Raw, *const Request) -> bool>,
    pub scratch: *mut u8,
}

#[repr(C)]
pub struct Operations {
    pub band: unsafe extern "C" fn(Raw, i32, i32) -> *const u8,
    release: unsafe extern "C" fn(Raw),
    prepare: Option<unsafe extern "C" fn(Raw) -> bool>,
    release_pixels: Option<unsafe extern "C" fn(Raw)>,
    pub scratch: Option<unsafe extern "C" fn(Raw) -> *mut u8>,
    #[cfg(x3)]
    pub plan_bytes: Option<unsafe extern "C" fn(Raw) -> usize>,
    pub all_prepared: bool,
}

// Pin offsets in pointer words on both sides, including padding after the bool.
const _: () = {
    let w = size_of::<Raw>();
    assert!(size_of::<Source>() == 2 * w && align_of::<Source>() == w);
    assert!(offset_of!(Source, owner) == 0 && offset_of!(Source, replay) == w);
    assert!(size_of::<Rows>() == 4 * w && align_of::<Rows>() == w);
    assert!(offset_of!(Rows, owner) == 0 && offset_of!(Rows, paint) == w);
    assert!(offset_of!(Rows, popup) == 2 * w && offset_of!(Rows, scratch) == 3 * w);
    let tail = if cfg!(x3) { 6 } else { 5 };
    assert!(size_of::<Operations>() == (tail + 1) * w && align_of::<Operations>() == w);
    assert!(offset_of!(Operations, band) == 0 && offset_of!(Operations, release) == w);
    assert!(offset_of!(Operations, prepare) == 2 * w);
    assert!(offset_of!(Operations, release_pixels) == 3 * w);
    assert!(offset_of!(Operations, scratch) == 4 * w);
    #[cfg(x3)]
    assert!(offset_of!(Operations, plan_bytes) == 5 * w);
    assert!(offset_of!(Operations, all_prepared) == tail * w);
};

impl Source {
    // Caller holds the live source until replay pins it. A visitor can replace it,
    // so never borrow the source across the call or read it on return.
    pub unsafe fn visit(src: *const Self, visitor: Option<Use>, context: Raw) -> bool {
        if src.is_null() || visitor.is_none() {
            return false;
        }
        let (owner, replay) = ((*src).owner, (*src).replay);
        replay(owner, visitor, context, ptr::null_mut(), false)
    }

    // Native caller provides a fresh, exclusive output with capture flags set.
    pub unsafe fn capture(src: *const Self, out: *mut Detached, repeat: bool) -> bool {
        if src.is_null() || out.is_null() {
            return false;
        }
        let (owner, replay) = ((*src).owner, (*src).replay);
        replay(owner, None, ptr::null_mut(), out, repeat)
    }
}

extern "C" {
    fn h4_take(rows: *mut Detached, owner: *mut Raw, ops: *mut *const Operations);
}

pub struct Loan {
    owner: Raw,
    ops: &'static Operations,
}

impl Loan {
    // Exclusive native handle. A successful take transfers the owner and its
    // static table. Even an owner with no payload can have a release operation.
    pub unsafe fn take(rows: *mut Detached) -> Option<Self> {
        if rows.is_null() {
            return None;
        }
        let (mut owner, mut ops) = (ptr::null_mut(), ptr::null());
        h4_take(rows, &mut owner, &mut ops);
        assert!(!ops.is_null() || owner.is_null(), "stale owner after take");
        Some(Self {
            owner,
            ops: ops.as_ref()?,
        })
    }

    pub fn prepare(slot: &mut Option<Self>) -> bool {
        let Some(loan) = slot.take() else {
            return false;
        };
        if loan.ops.prepare.is_some_and(|f| !unsafe { f(loan.owner) }) {
            return false;
        }
        *slot = Some(loan);
        true
    }

    pub fn all_prepared(&self) -> bool {
        self.ops.all_prepared
    }

    #[cfg(x3)]
    pub fn plan_bytes(&self) -> usize {
        self.ops.plan_bytes.map_or(0, |f| unsafe { f(self.owner) })
    }

    // Use only while prepared. Scratch expires on the next band read and
    // neither pointer survives a pixel release or another preparation.
    pub unsafe fn scratch(&mut self) -> *mut u8 {
        self.ops.scratch.map_or(ptr::null_mut(), |f| f(self.owner))
    }

    pub unsafe fn band(&mut self, first: i32, count: i32) -> *const u8 {
        (self.ops.band)(self.owner, first, count)
    }

    pub fn release_pixels(&mut self) -> bool {
        let Some(f) = self.ops.release_pixels else {
            return false;
        };
        unsafe { f(self.owner) };
        true
    }
}

impl Drop for Loan {
    fn drop(&mut self) {
        unsafe { (self.ops.release)(self.owner) }
    }
}
