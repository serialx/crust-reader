// SAFETY(unsafe_code): mirror the malloc and PSRAM domain pairs in RustAppResources.cpp.
pub use crust_sys::{
    heap_caps_get_free_size as free_bytes, heap_caps_get_largest_free_block as largest_block,
    InternalHeap,
};

pub(super) fn allocate(domain: u8, bytes: usize) -> *mut u8 {
    if domain == super::PSRAM_ONLY {
        crust_sys::allocate_psram(bytes)
    } else {
        // SAFETY: malloc takes only a size. The owner checks for null.
        unsafe { crust_sys::malloc(bytes) }
    }
}

pub(super) unsafe fn release(domain: u8, data: *mut u8, _: usize) {
    if domain == super::PSRAM_ONLY {
        crust_sys::release_psram(data);
    } else {
        crust_sys::free(data);
    }
}
