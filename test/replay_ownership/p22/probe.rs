//! Build the shipping owners over the scripted world.
#![allow(dead_code, static_mut_refs)]
type Raw = *mut core::ffi::c_void;
extern crate alloc as std_alloc;

include!("owners.rs");

use app::epub::children::lookup_bands::publication_physical::{allocate, free};
use core::alloc::GlobalAlloc;

// Rust owners allocate from the scripted world too, so it can refuse and trace them.
struct World;
unsafe impl GlobalAlloc for World {
    unsafe fn alloc(&self, layout: core::alloc::Layout) -> *mut u8 {
        allocate(layout.size())
    }
    unsafe fn dealloc(&self, data: *mut u8, _: core::alloc::Layout) {
        free(data)
    }
}
#[global_allocator]
static WORLD: World = World;
