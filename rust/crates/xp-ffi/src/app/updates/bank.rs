// SAFETY(unsafe_code): The C heap is the firmware default heap, including the board's external RAM policy.
//! Catalogue and label growth must use the same heap as the canvas. A
//! global Vec on boards with PSRAM would force all requests into internal RAM.
extern crate alloc;
use alloc::alloc::{AllocError, Allocator, Layout};
use core::{ffi::c_void, ptr::NonNull};

extern "C" {
    fn malloc(n: usize) -> *mut c_void;
    fn free(p: *mut c_void);
}
#[derive(Clone, Copy)]
pub(super) struct Heap<const SLOT: usize = 0>;
pub(super) type Bank<T, const SLOT: usize = 0> = alloc::vec::Vec<T, Heap<SLOT>>;

// SAFETY: malloc and free are paired. Reject over-aligned types, and
// represent a zero-size allocation by a non-null aligned sentinel.
unsafe impl<const SLOT: usize> Allocator for Heap<SLOT> {
    fn allocate(&self, layout: Layout) -> Result<NonNull<[u8]>, AllocError> {
        if layout.align() > size_of::<usize>() {
            return Err(AllocError);
        }
        let p = if layout.size() == 0 {
            NonNull::<usize>::dangling().cast()
        } else {
            // Keep the native row reservation, including its heap class
            // on boards that route large requests to external RAM. A Vec
            // sees exactly its logical capacity, never the spare bytes.
            let bytes = if SLOT != 0 && cfg!(target_pointer_width = "32") {
                layout
                    .size()
                    .div_ceil(20)
                    .checked_mul(SLOT)
                    .ok_or(AllocError)?
                    .max(layout.size())
            } else {
                layout.size()
            };
            NonNull::new(unsafe { malloc(bytes) }.cast()).ok_or(AllocError)?
        };
        Ok(NonNull::slice_from_raw_parts(p, layout.size()))
    }
    unsafe fn deallocate(&self, p: NonNull<u8>, layout: Layout) {
        if layout.size() != 0 {
            free(p.as_ptr().cast())
        }
    }
}
