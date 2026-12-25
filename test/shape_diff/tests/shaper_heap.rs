//! Shaping when memory is refused. The heap checks and the allocator here are global, so this
//! file has one test.

mod shaper_support;

use shape_diff::{layout_fonts, set_heap_checks, CxxBuffer, Snapshot};
use shaper_support::*;
use std::{
    alloc::{GlobalAlloc, Layout, System},
    cell::Cell,
    ptr,
    sync::atomic::{AtomicUsize, Ordering},
};
use xp_shape::{
    buffer::{Buffer, RunContext},
    face::Scale,
    list::List,
    plan::Script,
    shaper::{max_run_length, reorder::reorder_for_display, shape_with},
};

thread_local! {
    /// Allocations of this thread that still succeed. Negative: all.
    static LEFT: Cell<i32> = const { Cell::new(-1) };
}

/// Fails on demand. It never sees the C++ allocations, which come from malloc.
struct Failing;

fn refuse() -> bool {
    LEFT.with(|left| match left.get() {
        0 => true,
        n => {
            left.set(n - i32::from(n > 0));
            false
        }
    })
}

unsafe impl GlobalAlloc for Failing {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        if refuse() {
            return ptr::null_mut();
        }
        System.alloc(layout)
    }
    unsafe fn dealloc(&self, block: *mut u8, layout: Layout) {
        System.dealloc(block, layout)
    }
    unsafe fn realloc(&self, block: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        if refuse() {
            return ptr::null_mut();
        }
        System.realloc(block, layout, size)
    }
}

#[global_allocator]
static ALLOCATOR: Failing = Failing;

fn with_allocations<T>(allowed: i32, f: impl FnOnce() -> T) -> T {
    LEFT.with(|left| left.set(allowed));
    let out = f();
    LEFT.with(|left| left.set(-1));
    out
}

/// The most bytes the heap checks allow.
static LIMIT: AtomicUsize = AtomicUsize::new(usize::MAX);
fn rust_check(bytes: usize) -> bool {
    bytes <= LIMIT.load(Ordering::Relaxed)
}
extern "C" fn cxx_check(bytes: usize) -> bool {
    rust_check(bytes)
}

#[test]
fn refused_memory() {
    let fonts = layout_fonts();
    let faces = Faces::new(&fonts[2].bytes).unwrap();
    let (plan, cxx_plan) = faces.plans(Script::Devanagari, &[0; 4]).unwrap();
    let lookups = CxxLookups::new(&faces.cxx);
    let scale = Scale::new(2133, 33, faces.rust.upem());
    let shape = |text: &[u32], buffer: &mut Buffer| {
        let none = RunContext::default();
        shape_with(&lookups, &faces.rust, &scale, &plan, text, buffer, none)
    };
    set_heap_checks(Some(cxx_check), Some(rust_check));

    // The heap check refuses longer runs, and those that fit the reservation never ask it.
    let mut rust = Buffer::new();
    let mut cxx = CxxBuffer::new();
    let mut results = Vec::new();
    for (limit, length) in [
        (0, 1),
        (62 * 36, 10),
        (62 * 36 - 1, 11),
        (0, 10),
        (0, 11),
        (0, 0),
        (62 * 56, 20),
        (0, 15),
    ] {
        LIMIT.store(limit, Ordering::Relaxed);
        let text: Vec<u32> = (0..length).map(|i| [0x0915, 0x094D][i % 2]).collect();
        let shaped = shape(&text, &mut rust);
        let none = RunContext::default();
        let cxx_shaped = cxx_shape(&faces.cxx, &scale, &cxx_plan, &text, &mut cxx, none);
        assert_eq!(shaped, cxx_shaped, "{limit} {length}");
        Snapshot::from(&rust).assert_same(&cxx.snapshot(), format!("{limit} {length}"));
        assert!(rust.successful);
        assert!(shaped == (length <= max_run_length(&rust)) || length == 0);
        results.push(shaped);
    }
    assert_eq!(results, [false, true, false, true, false, true, true, true]);
    set_heap_checks(None, None);

    // The allocator fails although the check allowed the size: refused in the same way. Four
    // lists are reserved, and nothing else is allocated.
    let text = [0x0915, 0x094D, 0x0937, 0x093F];
    for allowed in 0..4 {
        let mut buffer = Buffer::new();
        assert!(!with_allocations(allowed, || buffer.prepare(24)));
        assert!(buffer.successful && max_run_length(&buffer) == 0);
        assert!(shape(&text, &mut buffer), "usable later");
    }

    // Display reordering: a split vowel makes the text longer than the reservation.
    let text = "ො".repeat(1) + &"කො".repeat(40);
    let mut out = List::new();
    let mut allowed = 0;
    while !with_allocations(allowed, || reorder_for_display(text.as_bytes(), &mut out)) {
        out = List::new();
        allowed += 1;
    }
    assert!(allowed >= 2, "the text must grow");
    assert_eq!(cxx_reorder(text.as_bytes()).as_deref(), Some(&out[..]));
}
