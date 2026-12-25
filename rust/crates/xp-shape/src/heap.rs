//! The check that the shaper asks before it takes heap memory that depends on the font or
//! the text (plan filters, buffer growth).

use core::{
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
