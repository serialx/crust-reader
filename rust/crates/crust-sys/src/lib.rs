// SAFETY(unsafe_code): owns SDK imports, the capability allocator and native buffer boundaries.
#![no_std]

use core::alloc::{GlobalAlloc, Layout};
use core::ffi::c_void;

unsafe extern "C" {
    /// The caller lends XpUiUtilityFacts and XpUiSettingsLayout while the renderer is live.
    pub fn xp_settings_shell_metrics(facts: *mut c_void, layout: *mut c_void);
    fn heap_caps_malloc(size: usize, caps: u32) -> *mut c_void;
    fn heap_caps_aligned_alloc(alignment: usize, size: usize, caps: u32) -> *mut c_void;
    fn heap_caps_free(ptr: *mut c_void);
    fn heap_caps_realloc(ptr: *mut c_void, size: usize, caps: u32) -> *mut c_void;
}

/// The settings writer lends the current sink for a single append. A non-null
/// result is writable for exactly the requested length until the next append.
/// Neither pointer may outlive the synchronous save.
pub type SettingsSpan = unsafe extern "C" fn(*mut c_void, usize) -> *mut u8;

pub struct InternalHeap;

// ESP-IDF esp_heap_caps.h: byte-addressable internal RAM, including on S3.
const HEAP_CAPS: u32 = (1 << 2) | (1 << 11);

unsafe impl GlobalAlloc for InternalHeap {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        // The Rust owner releases this allocation through dealloc; null means OOM.
        if layout.align() > 4 {
            heap_caps_aligned_alloc(layout.align(), layout.pad_to_align().size(), HEAP_CAPS).cast()
        } else {
            heap_caps_malloc(layout.size(), HEAP_CAPS).cast()
        }
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        if layout.align() <= 4 {
            return heap_caps_realloc(ptr.cast(), size, HEAP_CAPS).cast();
        }
        let replacement = self.alloc(Layout::from_size_align_unchecked(size, layout.align()));
        if !replacement.is_null() {
            core::ptr::copy_nonoverlapping(ptr, replacement, layout.size().min(size));
            self.dealloc(ptr, layout);
        }
        replacement
    }

    unsafe fn dealloc(&self, ptr: *mut u8, _layout: Layout) {
        heap_caps_free(ptr.cast());
    }
}

#[cfg(target_os = "none")]
unsafe extern "C" {
    pub fn malloc(bytes: usize) -> *mut u8;
    pub fn free(data: *mut u8);
    // SAFETY: The heap queries report sizes for any capability mask.
    pub safe fn heap_caps_get_free_size(caps: u32) -> usize;
    // SAFETY: A capability mask does not borrow any caller state.
    pub safe fn heap_caps_get_largest_free_block(caps: u32) -> usize;
}

#[cfg(target_os = "none")]
pub fn allocate_psram(bytes: usize) -> *mut u8 {
    // SAFETY: HalMemory::allocatePsram uses SPIRAM | 8BIT, no caller pointers.
    unsafe { heap_caps_malloc(bytes, (1 << 10) | (1 << 2)).cast() }
}

#[cfg(target_os = "none")]
/// # Safety
/// The block must have come from allocate_psram and still be exclusively owned.
pub unsafe fn release_psram(data: *mut u8) {
    heap_caps_free(data.cast())
}

#[cfg(not(target_os = "none"))]
pub fn trace(bytes: &[u8]) {
    // Use an unbuffered write even from the allocator. No recursion through stdio.
    unsafe extern "C" {
        fn write(fd: i32, data: *const u8, len: usize) -> isize;
    }
    // SAFETY: stdout consumes this complete borrow synchronously.
    unsafe {
        write(1, bytes.as_ptr(), bytes.len());
    }
}

#[cfg(target_os = "none")]
unsafe extern "C" {
    // SAFETY: these Arduino and IDF operations accept only value arguments.
    pub safe fn millis() -> u32;
    // SAFETY: called from the loop task, with no borrowed scheduler state.
    pub safe fn delay(ms: u32);
    // SAFETY: yields the current task without borrowing caller state.
    #[link_name = "yield"]
    pub safe fn yield_task();
    // SAFETY: the monotonic counter is a read-only value.
    pub safe fn esp_timer_get_time() -> i64;
    // SAFETY: StartupResources consumes two booleans synchronously.
    pub safe fn logStartupActivity(crash: bool, entering: bool);
}

// Logging.h has the same C++ ABI in the firmware and in the native driver.
unsafe extern "C" {
    #[link_name = "_Z9logPrintfPKcS0_S0_z"]
    pub fn log_printf(level: *const u8, tag: *const core::ffi::c_char, format: *const u8, ...);
}

#[cfg(target_os = "none")]
unsafe extern "C" {
    // SAFETY: the application is initialized before either task starts.
    pub safe fn xp_platform_render_lock() -> core::ptr::NonNull<c_void>;
    // SAFETY: a failed non-blocking take returns null.
    pub safe fn xp_platform_render_try_lock() -> Option<core::ptr::NonNull<c_void>>;
    pub fn xp_platform_render_unlock(token: core::ptr::NonNull<c_void>);
    // SAFETY: the mutex holder query only observes the current task.
    pub safe fn xp_platform_render_owned() -> u8;
    // SAFETY: the static spinlock is installed before the first model access.
    pub safe fn xp_platform_model_lock();
    pub fn xp_platform_model_unlock();
    // SAFETY: the caller sends only a notification and lends no data.
    pub safe fn xp_platform_notify_render();
}
