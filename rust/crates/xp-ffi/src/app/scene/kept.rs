//! Shown screens that Rust owns and that can outlive their activity.
//!
//! `Head` has the layout of `OwnedPresentation` in PresentationSource.h, so the renderer and a
//! popup treat a Rust owner like a C++ one. Every function here needs the render lock.
use super::list::{Replay, Use};
use alloc::boxed::Box;
use core::{
    alloc::Layout,
    ffi::c_void,
    mem::{offset_of, size_of},
    ptr::{self, NonNull},
    sync::atomic::AtomicU32,
};

extern crate alloc;
type Raw = *mut c_void;

/// One static table per kind of owner. The two functions are named exports of that owner:
/// `rows` calls `value` and `destroy` calls `destroy`, both with the type that `allocate` got.
#[repr(C)]
pub(in crate::app) struct Operations {
    pub(in crate::app) rows: unsafe extern "C" fn(*mut Head, Use, Raw, Raw, bool) -> bool,
    pub(in crate::app) destroy: unsafe extern "C" fn(*mut Head),
}

#[repr(C)]
pub(in crate::app) struct Head {
    owner: Raw,
    replay: Replay,
    operations: *const Operations,
    /// Equal to the head itself unless the screen is a layer above another one.
    underlying: *const c_void,
    pinned: *mut Head,
    references: AtomicU32,
}
const _: () = {
    let w = size_of::<Raw>();
    assert!(size_of::<Head>() == 6 * w && size_of::<Operations>() == 2 * w);
    assert!(offset_of!(Head, owner) == 0 && offset_of!(Head, replay) == w);
    assert!(offset_of!(Head, operations) == 2 * w && offset_of!(Head, underlying) == 3 * w);
    assert!(offset_of!(Head, pinned) == 4 * w && offset_of!(Head, references) == 5 * w);
    assert!(offset_of!(Operations, rows) == 0 && offset_of!(Operations, destroy) == w);
};

impl Drop for Head {
    fn drop(&mut self) {
        if !self.pinned.is_null() {
            unsafe { release_reference(self.pinned) }
        }
    }
}

#[repr(C)]
struct Stored<T> {
    head: Head,
    value: T,
}

extern "C" {
    fn xp_native_screen_mark() -> Replay;
    fn xp_native_screen_keep(next: *mut Head);
    fn xp_native_screen_release(screen: *const Head) -> bool;
}

// The C3 target uses the compiler atomic runtime for read-modify-write operations.
unsafe fn add(references: *const AtomicU32, count: u32) -> u32 {
    #[cfg(target_has_atomic = "32")]
    {
        (*references).fetch_add(count, core::sync::atomic::Ordering::AcqRel)
    }
    #[cfg(not(target_has_atomic = "32"))]
    {
        extern "C" {
            fn __atomic_fetch_add_4(value: *mut u32, count: u32, order: i32) -> u32;
        }
        const ACQ_REL: i32 = 4;
        __atomic_fetch_add_4((*references).as_ptr(), count, ACQ_REL)
    }
}

unsafe fn release_reference(head: *mut Head) {
    if add(ptr::addr_of!((*head).references), 1u32.wrapping_neg()) == 1 {
        ((*(*head).operations).destroy)(head)
    }
}

/// The memory of a whole screen with only its head written. All kinds share it: with one copy of
/// the allocation per kind the compiler splits the crate in another way, and the frame of the
/// unrelated `lookup_bands::redraw::Rows::prepare` grows by 64 bytes.
#[inline(never)]
unsafe fn head(layout: Layout, operations: &'static Operations) -> Option<NonNull<Head>> {
    let screen = NonNull::new(alloc::alloc::alloc(layout).cast::<Head>())?;
    let owner = screen.as_ptr();
    owner.write(Head {
        owner: owner.cast(),
        replay: xp_native_screen_mark(),
        operations,
        underlying: owner.cast(),
        pinned: ptr::null_mut(),
        references: AtomicU32::new(1),
    });
    Some(screen)
}

/// One counted reference to a screen with the operands `T`. Drop gives it back.
pub(in crate::app) struct Kept<T>(NonNull<Stored<T>>);

impl<T> Kept<T> {
    /// `None` if the memory is refused. Then `value` does not run, so nothing leaves the activity.
    ///
    /// # Safety
    /// The functions of `operations` must use the same `T`.
    pub(in crate::app) unsafe fn allocate(
        operations: &'static Operations,
        value: impl FnOnce() -> T,
    ) -> Option<Self> {
        let screen = head(Layout::new::<Stored<T>>(), operations)?.cast::<Stored<T>>();
        ptr::addr_of_mut!((*screen.as_ptr()).value).write(value());
        Some(Self(screen))
    }

    /// The screen's source, for a comparison with the displayed one.
    pub(in crate::app) fn source(&self) -> *const c_void {
        self.0.as_ptr().cast()
    }

    pub(in crate::app) fn get(&self) -> &T {
        unsafe { &(*self.0.as_ptr()).value }
    }
    pub(in crate::app) fn get_mut(&self) -> *mut T {
        unsafe { ptr::addr_of_mut!((*self.0.as_ptr()).value) }
    }
    /// One more reference to the owner that a callback got.
    pub(in crate::app) unsafe fn retain(head: *mut Head) -> Self {
        add(ptr::addr_of!((*head).references), 1);
        Self(NonNull::new_unchecked(head.cast()))
    }
    /// The screen below this layer.
    pub(in crate::app) unsafe fn root(&self) -> *const c_void {
        (*self.0.as_ptr()).head.underlying
    }
    pub(in crate::app) unsafe fn replace_root(&self, source: *const c_void) {
        replace(ptr::addr_of_mut!((*self.0.as_ptr()).head), source)
    }

    /// End the hold of the renderer early. False if it keeps another screen or none.
    pub(in crate::app) unsafe fn release(&self) -> bool {
        xp_native_screen_release(self.0.as_ptr().cast())
    }
}

impl<T> Clone for Kept<T> {
    fn clone(&self) -> Self {
        unsafe { add(ptr::addr_of!((*self.0.as_ptr()).head.references), 1) };
        Self(self.0)
    }
}

impl<T> Drop for Kept<T> {
    fn drop(&mut self) {
        unsafe { release_reference(self.0.as_ptr().cast()) }
    }
}

/// Keep this screen while the next one opens. The renderer takes the reference and drops it at the
/// first complete replacement. `None`, after a refused allocation, keeps no screen.
pub(in crate::app) unsafe fn keep<T>(next: Option<Kept<T>>) {
    let head = next.map_or(ptr::null_mut(), |screen| {
        let head = screen.0.as_ptr().cast();
        core::mem::forget(screen);
        head
    });
    xp_native_screen_keep(head)
}

unsafe fn from(source: *const c_void) -> Option<*mut Head> {
    let source = source.cast::<Head>();
    (!source.is_null() && ptr::fn_addr_eq((*source).replay, xp_native_screen_mark()))
        .then(|| (*source).owner.cast())
}
pub(in crate::app) unsafe fn owned(source: *const c_void) -> bool {
    from(source).is_some()
}
/// The shown source, if it is a popup above another screen.
pub(in crate::app) unsafe fn overlay(source: *const c_void) -> Option<*mut Head> {
    from(source).filter(|&head| !ptr::eq((*head).underlying, head.cast()))
}
/// The screen itself, or the one below a popup.
pub(in crate::app) unsafe fn root_of(source: *const c_void) -> *const c_void {
    from(source).map_or(source, |head| (*head).underlying)
}
#[inline(never)]
unsafe fn replace(head: *mut Head, source: *const c_void) {
    let next = from(source).unwrap_or(ptr::null_mut());
    if !next.is_null() {
        add(ptr::addr_of!((*next).references), 1);
    }
    let old = core::mem::replace(&mut (*head).pinned, next);
    if !old.is_null() {
        release_reference(old)
    }
    (*head).underlying = source;
}
pub(in crate::app) unsafe fn value_mut<T>(head: *mut Head) -> *mut T {
    ptr::addr_of_mut!((*head.cast::<Stored<T>>()).value)
}

/// The operands, for the `rows` function of an owner. A visitor can replace the screen meanwhile,
/// but the caller of `rows` holds a reference.
pub(in crate::app) unsafe fn value<'a, T>(head: *mut Head) -> &'a T {
    &(*head.cast::<Stored<T>>()).value
}

/// The body of the `destroy` function of an owner.
pub(in crate::app) unsafe fn destroy<T>(head: *mut Head) {
    drop(Box::from_raw(head.cast::<Stored<T>>()))
}
