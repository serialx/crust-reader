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

// esp-alloc 0.12 panics on the first region beyond the configured array.
// Check its actual capacity at compile time, including direct cargo builds.
#[cfg(feature = "buffered")]
const _: fn(&esp_alloc::HeapStats) = |stats| {
    let [_, _, _, ..] = &stats.region_stats;
};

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
    #[cfg(feature = "esp32c3")]
    esp_alloc::heap_allocator!(#[esp_hal::ram(reclaimed)] size: 66_320);
    let start = &raw mut __heap_start;
    let len = (&raw const __heap_end).addr() - start.addr();
    // SAFETY: runtime.x dedicates this aligned range exclusively to this heap.
    // Called once before any constructor or thread can allocate.
    let region = unsafe { HeapRegion::new(start, len, MemoryCapability::Internal.into()) };
    // SAFETY: no other region is registered in the linker-reserved gap.
    unsafe { HEAP.add_region(region) };
    // The C61 only has about 21 KiB between static data and the executor.
    // Both preview chips have a further 64 KiB in the bootloader's
    // dram2_seg (memory.x, dram2.x). This region cannot hold initialized
    // data. Use the HAL's reclaimed section for the internal radio and
    // DMA reserve before adding PSRAM as the third region.
    #[cfg(feature = "buffered")]
    esp_alloc::heap_allocator!(#[esp_hal::ram(reclaimed)] size: 65_536);
    MIN_FREE.with(|min| *min = HEAP.free());
}

const INTERNAL: u32 = 1 << 11;
const DMA: u32 = 1 << 3;

#[cfg(feature = "buffered")]
pub fn psram(peripheral: esp_hal::peripherals::PSRAM<'static>) {
    use esp_hal::psram::{Psram, PsramConfig};
    let config = PsramConfig {
        #[cfg(feature = "esp32c61")]
        ram_frequency: esp_hal::psram::SpiRamFreq::Freq40m,
        #[cfg(feature = "esp32s3")]
        mode: esp_hal::psram::PsramMode::OctalSpi,
        ..Default::default()
    };
    let memory = Psram::new(peripheral, config);
    let (base, bytes) = memory.raw_parts();
    if bytes != 0 {
        // SAFETY: the single PSRAM token yields the mapped range once at boot.
        let region = unsafe { HeapRegion::new(base, bytes, MemoryCapability::External.into()) };
        // SAFETY: PSRAM is disjoint from the internal linker region. The mapping
        // stays active for the program's lifetime, even across a flash write.
        unsafe { HEAP.add_region(region) };
        core::mem::forget(memory);
    }
    MIN_FREE.with(|min| *min = HEAP.free());
}

fn capability(caps: u32) -> Option<MemoryCapability> {
    if caps & SPIRAM != 0 {
        Some(MemoryCapability::External)
    } else if caps & (INTERNAL | DMA) != 0 {
        Some(MemoryCapability::Internal)
    } else {
        None
    }
}

fn allocate(layout: Layout, caps: u32) -> *mut u8 {
    if let Some(cap) = capability(caps) {
        // SAFETY: a checked nonzero layout, with a mandatory capability.
        return unsafe { HEAP.alloc_caps(cap.into(), layout) };
    }
    #[cfg(feature = "buffered")]
    if layout.size() > 16 * 1024 || heap_caps_get_free_size(INTERNAL) < 65536 + layout.size() {
        // Leave the last 64 KiB of internal memory for radio and DMA.
        // SAFETY: the caller included a nonempty header in layout.
        let p = unsafe { HEAP.alloc_caps(MemoryCapability::External.into(), layout) };
        if !p.is_null() || heap_caps_get_free_size(INTERNAL) < 65536 + layout.size() {
            return p;
        }
    }
    // SAFETY: layout includes the header even for a zero-size allocation.
    unsafe { HEAP.alloc(layout) }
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
    if caps & SPIRAM != 0 && caps & (INTERNAL | DMA) != 0 || !align.is_power_of_two() {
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
        let base = allocate(layout, caps);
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
    zeroed(count, size, 0)
}

fn zeroed(count: usize, size: usize, caps: u32) -> *mut u8 {
    let Some(bytes) = count.checked_mul(size) else {
        return ptr::null_mut();
    };
    let data = heap_caps_aligned_alloc(ALIGN, bytes, caps);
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
    // SAFETY: same ownership contract, no additional capabilities requested.
    unsafe { heap_caps_realloc(data, size, 0) }
}

#[unsafe(no_mangle)]
unsafe extern "C" fn heap_caps_realloc(data: *mut u8, size: usize, caps: u32) -> *mut u8 {
    if data.is_null() {
        return heap_caps_aligned_alloc(ALIGN, size, caps);
    }
    if size == 0 {
        // SAFETY: the caller relinquishes its live block.
        unsafe { free(data) };
        return ptr::null_mut();
    }
    // SAFETY: caller lends a live block exclusively. Keep it intact on failure.
    let h = unsafe { header(data) };
    let next = heap_caps_aligned_alloc(h.align, size, caps);
    if !next.is_null() {
        // SAFETY: disjoint allocations, bounded by both payloads.
        unsafe { ptr::copy_nonoverlapping(data, next, size.min(h.size)) };
        // SAFETY: ownership passed to the replacement block.
        unsafe { free(data) };
    }
    next
}

#[unsafe(no_mangle)]
extern "C" fn heap_caps_get_free_size(caps: u32) -> usize {
    capability(caps).map_or_else(|| HEAP.free(), |cap| HEAP.free_caps(cap.into()))
}

#[unsafe(no_mangle)]
extern "C" fn heap_caps_get_total_size(caps: u32) -> usize {
    let stats = HEAP.stats();
    let Some(cap) = capability(caps) else {
        return stats.size;
    };
    stats
        .region_stats
        .iter()
        .flatten()
        .filter(|region| region.capabilities.contains(cap))
        .map(|region| region.size)
        .sum()
}

#[unsafe(no_mangle)]
pub(super) extern "C" fn heap_caps_get_largest_free_block(caps: u32) -> usize {
    MIN_FREE.with(|_| largest(caps))
}

fn fits(size: usize, caps: u32) -> bool {
    let layout = Header { size, align: 8 }.layout().unwrap();
    // SAFETY: the probe uses the same nonzero layout as heap_caps_malloc.
    // No pointer escapes and no other thread can allocate during this query.
    let probe = allocate(layout, caps);
    if probe.is_null() {
        return false;
    }
    // SAFETY: live probe, same allocator and layout.
    unsafe { HEAP.dealloc(probe, layout) };
    true
}

fn largest(caps: u32) -> usize {
    let mut low = 0;
    let mut high = heap_caps_get_free_size(caps) + 1;
    while high - low > 1 {
        let size = (high + low) / 2;
        if fits(size, caps) {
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
        .find(|&n| fits(n, caps))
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
    heap_caps_aligned_alloc(ALIGN, size, INTERNAL)
}
#[unsafe(no_mangle)]
extern "C" fn calloc_internal(n: u32, size: usize) -> *mut u8 {
    zeroed(n as usize, size, INTERNAL)
}
#[unsafe(no_mangle)]
unsafe extern "C" fn free_internal(data: *mut u8) {
    // SAFETY: identical ownership and allocator to free.
    unsafe { free(data) }
}
#[unsafe(no_mangle)]
unsafe extern "C" fn realloc_internal(data: *mut u8, n: usize) -> *mut u8 {
    // SAFETY: the caller transfers the allocation exactly as for realloc.
    unsafe { heap_caps_realloc(data, n, INTERNAL) }
}
#[unsafe(no_mangle)]
extern "C" fn get_free_internal_heap_size() -> usize {
    heap_caps_get_free_size(INTERNAL)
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
