#![allow(unsafe_code)]
//! The check that the shaper asks before it takes heap memory that depends on the font or
//! the text (plan filters, buffer growth).

use alloc::boxed::Box;
use core::{
    alloc::Layout,
    mem, ptr,
    sync::atomic::{AtomicPtr, Ordering},
};

/// Whether that many more bytes may be allocated.
pub type HeapCheck = fn(bytes: usize) -> bool;

static CHECK: AtomicPtr<()> = AtomicPtr::new(ptr::null_mut());

/// Global; set it once, before shaping. `None` allows any size, which is the default.
pub fn set_heap_check(check: Option<HeapCheck>) {
    CHECK.store(
        check.map_or(ptr::null_mut(), |f| f as *mut ()),
        Ordering::Release,
    );
}

pub fn heap_available(bytes: usize) -> bool {
    // SAFETY: CHECK holds null or a `HeapCheck`, and `Option<fn>` is null for `None`.
    let check: Option<HeapCheck> = unsafe { mem::transmute(CHECK.load(Ordering::Acquire)) };
    check.is_none_or(|f| f(bytes))
}

/// A box, or `None` when there is no memory for it.
pub fn try_box<T>(make: impl FnOnce() -> T) -> Option<Box<T>> {
    const { assert!(mem::size_of::<T>() != 0) };
    // SAFETY: the layout has a size, and the block is initialised before it becomes a box.
    unsafe {
        let place = alloc::alloc::alloc(Layout::new::<T>()).cast::<T>();
        if place.is_null() {
            return None;
        }
        place.write(make());
        Some(Box::from_raw(place))
    }
}

/// A box whose memory is all zeros before `init` writes the fields that need more, so that a
/// large value never lies on the stack.
///
/// # Safety
/// After `init` the place holds a valid value.
pub unsafe fn zeroed_box<T>(init: impl FnOnce(*mut T)) -> Option<Box<T>> {
    const { assert!(mem::size_of::<T>() != 0) };
    let place = alloc::alloc::alloc(Layout::new::<T>()).cast::<T>();
    if place.is_null() {
        return None;
    }
    place.write_bytes(0, 1);
    init(place);
    Some(Box::from_raw(place))
}
