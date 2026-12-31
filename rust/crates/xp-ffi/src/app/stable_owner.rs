#![allow(unsafe_code)]
extern crate alloc;

use alloc::{alloc::alloc, boxed::Box};
use core::{alloc::Layout, mem::MaybeUninit, ops::Deref, ptr::NonNull};

// Initialize in place to keep large owners off the render-task stack.
// The initializer must initialize every field without failing or unwinding.
pub(crate) unsafe fn allocate<T>(initialize: impl FnOnce(*mut T)) -> Option<Box<T>> {
    const { assert!(core::mem::size_of::<T>() > 0) };
    let owner = NonNull::new(alloc(Layout::new::<T>()).cast::<T>())?;
    initialize(owner.as_ptr());
    Some(Box::from_raw(owner.as_ptr()))
}

/// Build only after admission. The slot also owns the allocation if build unwinds.
// Keep construction temporaries out of the frame that adopts the owner.
#[inline(never)]
pub(crate) fn initialized<T>(build: impl FnOnce() -> T) -> Option<Box<T>> {
    // SAFETY: an untouched slot is already valid as MaybeUninit<T>.
    let slot: Box<MaybeUninit<T>> = unsafe { allocate(|_| {}) }?;
    Some(Box::write(slot, build()))
}

// Sole owner of one existing Box allocation. Moving this handle must not retag
// the payload: App retains targets while moving owners between current/parents.
// Access is shared only; no &mut or ownership escape is provided. Drop restores
// the Box exactly once, after the enclosing owner's lifecycle cleanup.
pub(crate) struct StableOwner<T: ?Sized>(NonNull<T>);

impl<T: ?Sized> From<Box<T>> for StableOwner<T> {
    fn from(owner: Box<T>) -> Self {
        Self(NonNull::new(Box::into_raw(owner)).expect("Box is non-null"))
    }
}
impl<T: ?Sized> StableOwner<T> {
    pub(crate) fn pointer(&self) -> NonNull<T> {
        self.0
    }
}
impl<T: ?Sized> Deref for StableOwner<T> {
    type Target = T;
    fn deref(&self) -> &T {
        // The allocation is live until this sole owner drops; callers get no
        // mutable reference, and references cannot outlive the owner borrow.
        unsafe { self.0.as_ref() }
    }
}
impl<T: ?Sized> Drop for StableOwner<T> {
    fn drop(&mut self) {
        // No other owner can reconstruct the Box. App excludes target users
        // under its render lock before dropping an activity.
        unsafe { drop(Box::from_raw(self.0.as_ptr())) };
    }
}
