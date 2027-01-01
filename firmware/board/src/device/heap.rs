//! xp-ffi owns GlobalAlloc. Both its heap_caps calls and newlib use this region.
use core::{
    alloc::{GlobalAlloc, Layout},
    ptr,
};
use esp_alloc::{HEAP, HeapRegion, MemoryCapability};

const SPIRAM: u32 = 1 << 10;
const ALIGN: usize = 16;
// The free-block query borrows space briefly. Keep the low-water mark and
// other tasks' allocations independent of those temporary reservations.
static MIN_FREE: esp_sync::NonReentrantMutex<usize> = esp_sync::NonReentrantMutex::new(usize::MAX);

pub fn init() {
    unsafe extern "C" {
        static mut __heap_start: u8;
        static __heap_end: u8;
    }
    // The installed C3 bootloader has handed dram2_seg back to the app.
    // It is separate from the first region across the main executor stack.
    // Use the smaller region first. Otherwise the sleeping page's five
    // consecutive 8 KiB blocks can straddle the two heaps (1 + 4). Four
    // released blocks cannot hold a 32 KiB decoder window plus its header.
    esp_alloc::heap_allocator!(#[esp_hal::ram(reclaimed)] size: 66_320);
    let start = &raw mut __heap_start;
    let len = (&raw const __heap_end).addr() - start.addr();
    // SAFETY: runtime.x dedicates this aligned range exclusively to this heap.
    // Called once before any constructor or thread can allocate.
    let region = unsafe { HeapRegion::new(start, len, MemoryCapability::Internal.into()) };
    // SAFETY: no other region is registered in the linker-reserved gap.
    unsafe { HEAP.add_region(region) };
    MIN_FREE.with(|min| *min = HEAP.free());
}

// Reserve the prefix for free(), which receives neither size nor alignment.
#[repr(C)]
#[derive(Clone, Copy)]
struct Header {
    size: usize,
    align: usize,
}

impl Header {
    fn layout(self) -> Option<Layout> {
        Layout::from_size_align(self.align.checked_add(self.size.max(1))?, self.align).ok()
    }
}

#[unsafe(no_mangle)]
extern "C" fn heap_caps_aligned_alloc(align: usize, size: usize, caps: u32) -> *mut u8 {
    if caps & SPIRAM != 0 || !align.is_power_of_two() {
        return ptr::null_mut();
    }
    let header = Header {
        size,
        align: align.max(size_of::<Header>()),
    };
    let Some(layout) = header.layout() else {
        return ptr::null_mut();
    };
    // SAFETY: nonzero layout includes an aligned prefix large enough for Header.
    let base = MIN_FREE.with(|min| {
        // SAFETY: layout includes the header even for a zero-size allocation.
        let base = unsafe { HEAP.alloc(layout) };
        *min = (*min).min(HEAP.free());
        base
    });
    if base.is_null() {
        return base;
    }
    let data = base.wrapping_add(header.align);
    // SAFETY: prefix is aligned and reserved for this header.
    unsafe { data.cast::<Header>().wrapping_sub(1).write(header) };
    data
}

unsafe fn header(data: *mut u8) -> Header {
    // SAFETY: caller supplies a live payload of this heap.
    unsafe { data.cast::<Header>().wrapping_sub(1).read() }
}

#[unsafe(no_mangle)]
extern "C" fn heap_caps_malloc(size: usize, caps: u32) -> *mut u8 {
    heap_caps_aligned_alloc(8, size, caps)
}

#[unsafe(no_mangle)]
extern "C" fn malloc(size: usize) -> *mut u8 {
    heap_caps_aligned_alloc(ALIGN, size, 0)
}

#[unsafe(no_mangle)]
extern "C" fn calloc(count: usize, size: usize) -> *mut u8 {
    let Some(bytes) = count.checked_mul(size) else {
        return ptr::null_mut();
    };
    let data = malloc(bytes);
    if !data.is_null() {
        // SAFETY: this new block is exclusively owned until return.
        unsafe { data.write_bytes(0, bytes) }
    }
    data
}

#[unsafe(no_mangle)]
unsafe extern "C" fn free(data: *mut u8) {
    if data.is_null() {
        return;
    }
    // SAFETY: callers return a live allocation from this heap once, by its payload address.
    let h = unsafe { header(data) };
    // SAFETY: recover the original prefix and exact allocation layout.
    unsafe { HEAP.dealloc(data.wrapping_sub(h.align), h.layout().unwrap()) };
}

#[unsafe(no_mangle)]
unsafe extern "C" fn heap_caps_free(data: *mut u8) {
    // SAFETY: same contract as free.
    unsafe { free(data) }
}

#[unsafe(no_mangle)]
unsafe extern "C" fn realloc(data: *mut u8, size: usize) -> *mut u8 {
    if data.is_null() {
        return malloc(size);
    }
    if size == 0 {
        // SAFETY: the caller relinquishes its live block.
        unsafe { free(data) };
        return ptr::null_mut();
    }
    // SAFETY: caller lends a live block exclusively. Keep it intact on failure.
    let h = unsafe { header(data) };
    let next = heap_caps_aligned_alloc(h.align, size, 0);
    if !next.is_null() {
        // SAFETY: disjoint allocations, bounded by both payloads.
        unsafe { ptr::copy_nonoverlapping(data, next, size.min(h.size)) };
        // SAFETY: ownership passed to the replacement block.
        unsafe { free(data) };
    }
    next
}

#[unsafe(no_mangle)]
unsafe extern "C" fn heap_caps_realloc(data: *mut u8, size: usize, caps: u32) -> *mut u8 {
    if caps & SPIRAM != 0 {
        return ptr::null_mut();
    }
    // SAFETY: same contract as realloc.
    unsafe { realloc(data, size) }
}

#[unsafe(no_mangle)]
extern "C" fn heap_caps_get_free_size(caps: u32) -> usize {
    if caps & SPIRAM != 0 { 0 } else { HEAP.free() }
}

#[unsafe(no_mangle)]
extern "C" fn heap_caps_get_total_size(caps: u32) -> usize {
    if caps & SPIRAM != 0 {
        0
    } else {
        HEAP.stats().size
    }
}

#[unsafe(no_mangle)]
pub(super) extern "C" fn heap_caps_get_largest_free_block(caps: u32) -> usize {
    if caps & SPIRAM != 0 {
        return 0;
    }
    MIN_FREE.with(|_| largest())
}

fn fits(size: usize) -> bool {
    let layout = Header { size, align: 8 }.layout().unwrap();
    // SAFETY: the probe uses the same nonzero layout as heap_caps_malloc.
    // No pointer escapes and no other thread can allocate during this query.
    let probe = unsafe { HEAP.alloc(layout) };
    if probe.is_null() {
        return false;
    }
    // SAFETY: live probe, same allocator and layout.
    unsafe { HEAP.dealloc(probe, layout) };
    true
}

fn largest() -> usize {
    let mut low = 0;
    let mut high = HEAP.free() + 1;
    while high - low > 1 {
        let size = (high + low) / 2;
        if fits(size) {
            low = size;
        } else {
            high = size;
        }
    }
    // LLFF rejects a four-byte tail too small to store a hole, yet accepts
    // an exact fit. Check the two following word boundaries as well.
    (1..=2)
        .rev()
        .map(|words| low + words * 4)
        .find(|&n| fits(n))
        .unwrap_or(low)
}

pub fn log() {
    esp_println::println!(
        "heap free={} largest={}",
        HEAP.free(),
        heap_caps_get_largest_free_block(0)
    );
}

#[unsafe(no_mangle)]
extern "C" fn heap_caps_get_minimum_free_size(caps: u32) -> usize {
    if caps & SPIRAM != 0 {
        return 0;
    }
    MIN_FREE.with(|min| *min)
}

// esp-radio's compat/malloc.rs ABI. Every heap region on C3 is internal.
// Radio objects can be freed by either spelling, so keep one prefix layout.
#[unsafe(no_mangle)]
extern "C" fn malloc_internal(size: usize) -> *mut u8 {
    malloc(size)
}
#[unsafe(no_mangle)]
extern "C" fn calloc_internal(n: u32, size: usize) -> *mut u8 {
    calloc(n as usize, size)
}
#[unsafe(no_mangle)]
unsafe extern "C" fn free_internal(data: *mut u8) {
    // SAFETY: identical ownership and allocator to free.
    unsafe { free(data) }
}
#[unsafe(no_mangle)]
unsafe extern "C" fn realloc_internal(data: *mut u8, n: usize) -> *mut u8 {
    // SAFETY: the caller transfers the allocation exactly as for realloc.
    unsafe { realloc(data, n) }
}
#[unsafe(no_mangle)]
extern "C" fn get_free_internal_heap_size() -> usize {
    HEAP.free()
}

// esp-alloc invokes this after releasing its own lock. Include contemporary
// radio allocations and Rust allocations in the handshake minimum, too.
static HANDSHAKE: esp_sync::NonReentrantMutex<Option<usize>> =
    esp_sync::NonReentrantMutex::new(None);

pub fn start_handshake() -> usize {
    HANDSHAKE.with(|low| {
        let n = HEAP.free();
        *low = Some(n);
        n
    })
}
pub fn end_handshake() -> usize {
    HANDSHAKE.with(|low| low.take().unwrap())
}

#[unsafe(no_mangle)]
fn _esp_alloc_alloc(
    heap: &esp_alloc::EspHeap,
    _: esp_alloc::export::enumset::EnumSet<MemoryCapability>,
    ptr: usize,
    _: usize,
) {
    if ptr != 0 {
        HANDSHAKE.with(|low| {
            if let Some(n) = low {
                *n = (*n).min(heap.free());
            }
        });
    }
}
#[unsafe(no_mangle)]
fn _esp_alloc_dealloc(_: &esp_alloc::EspHeap, _: usize, _: usize) {}
