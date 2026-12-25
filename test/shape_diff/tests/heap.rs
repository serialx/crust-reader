//! Refused memory. The heap checks and the allocator here are global, so this file has one test.

use shape_diff::{
    assert_same_plan, layout_fonts, set_heap_checks, without_tables, CxxFace, CxxPlan, SCRIPTS,
};
use std::{
    alloc::{GlobalAlloc, Layout, System},
    cell::Cell,
    ptr,
    sync::Mutex,
};
use xp_shape::{
    buffer::Buffer,
    face::{Face, FaceTables},
    plan::Plan,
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
            if n > 0 {
                left.set(n - 1);
            }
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

/// Runs `f` with only `allowed` allocations.
fn with_allocations<T>(allowed: i32, f: impl FnOnce() -> T) -> T {
    LEFT.with(|left| left.set(allowed));
    let out = f();
    LEFT.with(|left| left.set(-1));
    out
}

/// Heap checks still to allow, and the sizes asked for: C++ first, then Rust.
static CHECKS: Mutex<[(usize, Vec<usize>); 2]> = Mutex::new([(0, Vec::new()), (0, Vec::new())]);

fn check(side: usize, bytes: usize) -> bool {
    let (left, sizes) = &mut CHECKS.lock().unwrap()[side];
    sizes.push(bytes);
    let allowed = *left > 0;
    *left = left.saturating_sub(1);
    allowed
}
extern "C" fn cxx_check(bytes: usize) -> bool {
    check(0, bytes)
}
fn rust_check(bytes: usize) -> bool {
    check(1, bytes)
}

fn allow(checks: usize) {
    *CHECKS.lock().unwrap() = [(checks, Vec::new()), (checks, Vec::new())];
}

/// The sizes both shapers asked for.
#[track_caller]
fn sizes(what: &str) -> Vec<usize> {
    let mut checks = CHECKS.lock().unwrap();
    let [cxx, rust] = &mut *checks;
    assert_eq!(rust.1, cxx.1, "{what}: sizes asked for, Rust then C++");
    std::mem::take(&mut rust.1)
}

#[test]
fn refused_memory_gives_the_same_plans_and_never_aborts() {
    set_heap_checks(Some(cxx_check), Some(rust_check));
    let mut outcomes = [0; 2];
    for font in layout_fonts() {
        // With all filters and plans, without them, and with plans only.
        for hidden in [&[][..], &[b"CPac", b"CPpl"], &[b"CPac"]] {
            let bytes = without_tables(&font.bytes, hidden);
            let face = Face::new(&FaceTables::from_sfnt(&bytes).unwrap()).unwrap();
            let cxx_face = CxxFace::new(&bytes).unwrap();
            for script in SCRIPTS {
                for load in [false, true] {
                    let what = &format!("{} {script:?} {} {load}", font.name, hidden.len());
                    // Refuse the first check, the second, ... until none is refused.
                    for allowed in 0.. {
                        allow(allowed);
                        let (mut rust, mut cxx) = (Plan::new(), CxxPlan::new());
                        let made = if load {
                            let made = cxx.load(&cxx_face, script, &[0; 4]);
                            assert_eq!(rust.load(&face, script, &[]), made, "{what}");
                            made
                        } else {
                            let made = cxx.build(&cxx_face, script, &[0; 4]);
                            assert_eq!(rust.build(&face, script, &[]), made, "{what}");
                            made
                        };
                        outcomes[usize::from(made)] += 1;
                        assert_same_plan(&rust, &face, &cxx, what);
                        if sizes(what).len() <= allowed {
                            break;
                        }
                    }
                    // Fail the first allocation, the second, ... until none fails.
                    let make = |plan: &mut Plan| {
                        if load {
                            plan.load(&face, script, &[])
                        } else {
                            plan.build(&face, script, &[])
                        }
                    };
                    allow(usize::MAX);
                    let mut whole = Plan::new();
                    let possible = make(&mut whole);
                    for allowed in 0..40 {
                        let mut plan = Plan::new();
                        // The recorded sizes must not need an allocation here.
                        set_heap_checks(None, None);
                        let made = with_allocations(allowed, || make(&mut plan));
                        set_heap_checks(Some(cxx_check), Some(rust_check));
                        assert!(possible || !made, "{what}");
                        // Lookups may run unfiltered, but no lookup is ever missing.
                        if made {
                            for (whole, part) in [
                                (&whole.lookups.gsub, &plan.lookups.gsub),
                                (&whole.lookups.gpos, &plan.lookups.gpos),
                            ] {
                                assert_eq!(whole[..], part[..], "{what}");
                            }
                        } else {
                            assert_eq!(plan.memory_bytes(), size_of::<Plan>(), "{what}");
                        }
                        if allowed == 39 {
                            assert_eq!(plan.memory_bytes(), whole.memory_bytes(), "{what}");
                        }
                    }
                }
            }
        }
    }
    assert!(outcomes.iter().all(|&n| n > 100), "{outcomes:?}");
    set_heap_checks(None, None);

    // A buffer whose reservation fails halfway keeps nothing, and can be used later.
    let mut buffer = Buffer::new();
    for allowed in 0..4 {
        assert!(!with_allocations(allowed, || buffer.prepare(100)));
        assert_eq!(buffer.info.capacity(), 0);
    }
    assert!(with_allocations(4, || buffer.prepare(100)));
    assert!(buffer.pos.capacity() >= 100 && buffer.indices.capacity() >= 100);
}
