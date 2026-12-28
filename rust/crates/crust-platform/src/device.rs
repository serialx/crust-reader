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

pub use crust_sys::{
    delay as delay_ms, logStartupActivity as log_startup, millis as now_ms, yield_task,
};

#[inline]
pub fn micros() -> u64 {
    crust_sys::esp_timer_get_time() as u64
}

pub use crust_sys::xp_platform_notify_render as notify_render;
pub(super) use crust_sys::{
    xp_platform_model_lock as take_model, xp_platform_model_unlock as give_model,
    xp_platform_render_lock as take_render, xp_platform_render_try_lock as try_render,
    xp_platform_render_unlock as give_render,
};

#[inline]
pub fn render_owned() -> bool {
    crust_sys::xp_platform_render_owned() != 0
}
