// SAFETY(unsafe_code): forward exact layouts to System and account only successful allocations.
//! Single-thread probe services. Counts cover requested bytes, not allocator overhead.
//! Free space is a runner-supplied contiguous budget, never a reading of the Mac's RAM.
use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;

#[derive(Default, Copy, Clone, Debug, PartialEq, Eq)]
pub struct Heap {
    pub blocks: usize,
    pub bytes: usize,
    pub attempts: usize,
    refuse: Option<usize>,
    budget: Option<usize>,
}

thread_local! {
    static HEAP: Cell<Heap> = const { Cell::new(Heap {
        blocks: 0, bytes: 0, attempts: 0, refuse: None, budget: None
    }) };
}

pub fn heap() -> Heap {
    HEAP.get()
}

pub fn configure_heap(budget: usize, refuse: Option<usize>) {
    assert_eq!(heap().blocks, 0);
    HEAP.set(Heap {
        budget: Some(budget),
        refuse,
        ..Heap::default()
    });
}

fn remaining(service: &str) -> usize {
    let h = heap();
    h.budget
        .or_else(|| std::env::var("CRUST_SIM_HEAP_BYTES").ok()?.parse().ok())
        .unwrap_or_else(|| {
            eprintln!("unserved {service}: no host heap budget");
            std::process::exit(86)
        })
        .saturating_sub(h.bytes)
}

pub fn free_bytes(_caps: u32) -> usize {
    remaining("heap_caps_get_free_size")
}

pub fn largest_block(_caps: u32) -> usize {
    remaining("heap_caps_get_largest_free_block")
}

fn reserve(old: usize, bytes: usize) -> Option<Heap> {
    let mut h = heap();
    h.attempts = h.attempts.wrapping_add(1);
    HEAP.set(h);
    h.bytes = h.bytes.checked_sub(old)?.checked_add(bytes)?;
    if h.refuse == Some(h.attempts) || h.budget.is_some_and(|limit| h.bytes > limit) {
        return None;
    }
    Some(h)
}

pub struct InternalHeap;

// SAFETY: System receives the original layouts. A failed realloc leaves its input live.
unsafe impl GlobalAlloc for InternalHeap {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        crust_sys::trace(b"call heap_caps_malloc\n");
        let Some(mut h) = reserve(0, layout.size()) else {
            return std::ptr::null_mut();
        };
        let ptr = System.alloc(layout);
        if !ptr.is_null() {
            h.blocks += 1;
            HEAP.set(h);
        }
        ptr
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        crust_sys::trace(b"call heap_caps_free\n");
        let mut h = heap();
        System.dealloc(ptr, layout);
        h.blocks -= 1;
        h.bytes -= layout.size();
        HEAP.set(h);
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        let Some(h) = reserve(layout.size(), size) else {
            return std::ptr::null_mut();
        };
        let next = System.realloc(ptr, layout, size);
        if !next.is_null() {
            HEAP.set(h);
        }
        next
    }
}

pub(super) fn allocate(_: u8, bytes: usize) -> *mut u8 {
    let Ok(layout) = Layout::from_size_align(bytes, 16) else {
        return std::ptr::null_mut();
    };
    // SAFETY: the caller excludes zero size and release reconstructs this layout.
    unsafe { InternalHeap.alloc(layout) }
}

pub(super) unsafe fn release(_: u8, data: *mut u8, bytes: usize) {
    InternalHeap.dealloc(data, Layout::from_size_align_unchecked(bytes, 16));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn refuse_second_preserves_first() {
        configure_heap(100, Some(2));
        let live = crate::Buffer::allocate(0, 64).unwrap();
        assert!(crate::Buffer::allocate(0, 8).is_none());
        assert_eq!((heap().blocks, heap().bytes, free_bytes(0)), (1, 64, 36));
        assert!(crate::Buffer::allocate(0, 37).is_none());
        drop(live);
        assert_eq!((heap().blocks, heap().bytes), (0, 0));
    }

    #[test]
    fn failed_growth_leaves_block_live() {
        configure_heap(100, Some(2));
        let live = crate::Buffer::allocate(0, 48).unwrap();
        // SAFETY: this is the layout of the still live Buffer and this attempt must fail.
        let ptr = unsafe {
            InternalHeap.realloc(live.as_ptr(), Layout::from_size_align(48, 16).unwrap(), 80)
        };
        assert!(ptr.is_null());
        assert_eq!(heap().bytes, 48);
        drop(live);
        assert_eq!(heap().blocks, 0);
    }
}

thread_local! {
    static MICROS: Cell<u64> = const { Cell::new(0) };
}

pub fn advance_us(delta: u64) {
    MICROS.set(micros().wrapping_add(delta));
}

pub fn micros() -> u64 {
    MICROS.get()
}

pub fn now_ms() -> u32 {
    crust_sys::trace(b"call millis\n");
    (micros() / 1000) as u32
}

pub fn delay_ms(ms: u32) {
    crust_sys::trace(b"call delay\n");
    advance_us(u64::from(ms) * 1000);
}

pub fn yield_task() {
    crust_sys::trace(b"yield\n");
}

pub fn log_startup(crash: bool, entering: bool) {
    crust_sys::trace(b"call logStartupActivity\n");
    crust_sys::trace(match (crash, entering) {
        (true, true) => b"activity enter Crash\n",
        (true, false) => b"activity exit Crash\n",
        (false, true) => b"activity enter Boot\n",
        (false, false) => b"activity exit Boot\n",
    });
}

#[test]
fn delays_cross_millis_wrap_without_waiting() {
    advance_us(u64::from(u32::MAX) * 1000 + 42);
    let start = now_ms();
    delay_ms(7);
    yield_task();
    assert_eq!(now_ms(), 6);
    assert_eq!(now_ms().wrapping_sub(start), 7);
    assert_eq!(micros() % 1000, 42);
}

use core::{ffi::c_void, ptr::NonNull};

thread_local! {
    static RENDER: Cell<bool> = const { Cell::new(false) };
    static MODEL: Cell<bool> = const { Cell::new(false) };
    static PENDING: Cell<bool> = const { Cell::new(false) };
}

pub(super) fn try_render() -> Option<NonNull<c_void>> {
    crust_sys::trace(b"call render.try_lock\n");
    acquire_render()
}

fn acquire_render() -> Option<NonNull<c_void>> {
    if RENDER.replace(true) {
        return None;
    }
    Some(RENDER.with(|state| NonNull::from(state).cast()))
}

pub(super) fn take_render() -> NonNull<c_void> {
    crust_sys::trace(b"call render.lock\n");
    acquire_render().expect("recursive render lock")
}

pub(super) unsafe fn give_render(token: NonNull<c_void>) {
    assert_eq!(token, RENDER.with(|state| NonNull::from(state).cast()));
    assert!(RENDER.replace(false));
    crust_sys::trace(b"call render.unlock\n");
}

pub fn render_owned() -> bool {
    crust_sys::trace(b"call render.owned\n");
    RENDER.get()
}

pub(super) fn take_model() {
    assert!(!MODEL.replace(true), "recursive model lock");
    crust_sys::trace(b"call model.lock\n");
}

pub(super) unsafe fn give_model() {
    assert!(MODEL.replace(false));
    crust_sys::trace(b"call model.unlock\n");
}

pub fn notify_render() {
    crust_sys::trace(b"call render.notify\n");
    PENDING.set(true);
}

/// Run the synchronous render step at most once per turn, never while looping.
pub fn drain_render(paint: impl FnOnce(&super::RenderGuard, *mut c_void)) {
    if PENDING.replace(false) {
        let guard = super::render_lock();
        paint(&guard, guard.0.as_ptr());
    }
}

#[test]
fn locks_are_exclusive_and_notifications_coalesce() {
    let guard = super::render_lock();
    assert!(render_owned());
    assert!(super::try_render_lock().is_none());
    drop(guard);
    assert!(!render_owned());
    notify_render();
    notify_render();
    drain_render(|_, _| assert!(render_owned()));
    drain_render(|_, _| panic!("duplicate refresh"));
    assert!(!render_owned());
}

#[test]
#[should_panic(expected = "recursive render lock")]
fn recursive_render_lock() {
    let _guard = super::render_lock();
    let _again = super::render_lock();
}

#[test]
#[should_panic(expected = "recursive model lock")]
fn recursive_model_lock() {
    let _guard = super::model_lock();
    let _again = super::model_lock();
}
