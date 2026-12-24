//! The popup layer as one archive. Sources.cpp counts its blocks and can refuse each of them.
extern crate layer as _;
use std::alloc::{GlobalAlloc, Layout, System};

extern "C" {
    fn permit() -> bool;
    fn count(blocks: i32);
}
struct Counted;
unsafe impl GlobalAlloc for Counted {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        if !permit() {
            return std::ptr::null_mut();
        }
        count(1);
        System.alloc(layout)
    }
    unsafe fn dealloc(&self, p: *mut u8, layout: Layout) {
        count(-1);
        System.dealloc(p, layout)
    }
}
#[global_allocator]
static HEAP: Counted = Counted;
