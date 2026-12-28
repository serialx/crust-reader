//! `xp_shape::service` with the board's memory, clock, card files and flash copies.
//! src/FontShaping.cpp has the native calls. test/font_shaping compiles this file too.

use core::{
    cell::{Cell, UnsafeCell},
    ffi::{c_char, c_void, CStr},
    marker::PhantomData,
    mem::MaybeUninit,
};
use xp_core::sdfont::io::Slot;
use xp_shape::{
    host::{Event, FontFile, Host, Limits},
    service::Shaping,
};

unsafe extern "C" {
    fn fiFontMalloc(bytes: usize) -> *mut c_void;
    fn fiFontFree(block: *mut c_void);
    #[cfg(not(crust_shipping))]
    fn esp_timer_get_time() -> i64;
    // SAFETY: The heap query sums free bytes for any capability mask.
    safe fn heap_caps_get_free_size(caps: u32) -> usize;
    // SAFETY: The heap query reports a size for any capability mask.
    safe fn heap_caps_get_largest_free_block(caps: u32) -> usize;
    fn xp_native_sd_handle_init(slot: *mut Slot);
    fn xp_native_sd_handle_destroy(slot: *mut Slot);
    fn xp_native_sd_file_open(slot: *mut Slot, path: *const c_char, size: *mut u32) -> u8;
    fn xp_native_sd_file_read(slot: *mut Slot, bytes: *mut u8, length: usize) -> i32;
    fn xp_native_sd_file_seek(slot: *mut Slot, offset: u32) -> u8;
    /// Takes or gives back the shaping lock. A task can take it again while it holds it.
    fn xp_native_shape_lock(take: bool);
    fn xp_native_shape_can_map(key: u32, length: u32) -> bool;
    fn xp_native_shape_map(path: *const c_char, offset: u32, key: u32, length: u32) -> *const u8;
    fn xp_native_shape_unmap(data: *const u8);
    fn xp_native_shape_log(event: u32, values: *const u32);
}

/// `ESP.getFreeHeap` and `ESP.getMaxAllocHeap` count internal memory, also with PSRAM.
const MALLOC_CAP_INTERNAL: u32 = 1 << 11;

pub(super) struct Device;

// SAFETY: the allocator aligns its blocks for any type, and a mapped table stays until `unmap`.
unsafe impl Host for Device {
    const LIMITS: Limits = if cfg!(feature = "psram") {
        Limits::PSRAM
    } else {
        Limits::INTERNAL
    };
    const FONT_FILES: bool = cfg!(feature = "vector-fonts");
    type File<'a> = OpenFile<'a>;

    fn allocate(bytes: usize) -> *mut u8 {
        unsafe { fiFontMalloc(bytes) }.cast()
    }
    unsafe fn free(block: *mut u8) {
        fiFontFree(block.cast());
    }
    fn free_heap() -> usize {
        heap_caps_get_free_size(MALLOC_CAP_INTERNAL)
    }
    fn largest_block() -> usize {
        heap_caps_get_largest_free_block(MALLOC_CAP_INTERNAL)
    }
    fn millis() -> u32 {
        #[cfg(crust_shipping)]
        return (crust_platform::micros() / 1000) as u32;
        #[cfg(not(crust_shipping))]
        {
            (unsafe { esp_timer_get_time() } as u64 / 1000) as u32
        }
    }

    #[inline(never)]
    fn log(event: Event) {
        let mut values = [0; 5];
        let kind = match event {
            Event::FaceReady {
                scale,
                glyphs,
                users,
                in_use,
            } => {
                values = [scale, glyphs, users, in_use as u32, 0];
                0
            }
            Event::Unusable => 1,
            Event::Refused {
                bytes,
                in_use,
                budget,
                free,
                largest,
            } => {
                values = [bytes, in_use, budget, free, largest].map(|value| value as u32);
                2
            }
            Event::TooDeep => {
                values[0] = xp_shape::buffer::MAX_NESTING_LEVEL as u32;
                3
            }
            Event::TooLarge { bytes } => {
                values[0] = bytes;
                4
            }
        };
        unsafe { xp_native_shape_log(kind, values.as_ptr()) };
    }

    fn with_file<T>(path: &CStr, read: impl FnOnce(&mut OpenFile<'_>) -> T) -> Option<T> {
        let mut slot = MaybeUninit::<Slot>::uninit();
        let slot = slot.as_mut_ptr();
        // SAFETY: the slot stays in place from `init` to `destroy`, which also closes the file.
        unsafe {
            xp_native_sd_handle_init(slot);
            let mut size = 0;
            let opened = xp_native_sd_file_open(slot, path.as_ptr(), &mut size) != 0;
            let result = opened.then(|| read(&mut OpenFile::new(slot, size)));
            xp_native_sd_handle_destroy(slot);
            result
        }
    }

    fn can_map(key: u32, length: u32) -> bool {
        unsafe { xp_native_shape_can_map(key, length) }
    }
    fn map(path: &CStr, offset: u32, key: u32, length: u32) -> *const u8 {
        // On a tight render stack avoid the deep ESP-IDF diagnostic on mapping failure.
        if Self::largest_block() < 256 {
            return core::ptr::null();
        }
        // SAFETY: the lock covers the open and copy. Only the flash mapping outlives path.
        unsafe { xp_native_shape_map(path.as_ptr(), offset, key, length) }
    }
    unsafe fn unmap(data: *const u8) {
        xp_native_shape_unmap(data);
    }
}

/// An open file in a native slot. A TTF or OTF file also has its first bytes in memory.
pub(super) struct OpenFile<'a> {
    slot: *mut Slot,
    size: u32,
    #[cfg(feature = "vector-fonts")]
    start: &'a [u8],
    borrowed: PhantomData<&'a [u8]>,
}

impl OpenFile<'_> {
    /// # Safety
    /// The slot holds an open file of this size as long as the value lives.
    unsafe fn new(slot: *mut Slot, size: u32) -> Self {
        Self {
            slot,
            size,
            #[cfg(feature = "vector-fonts")]
            start: &[],
            borrowed: PhantomData,
        }
    }

    /// A TTF or OTF file.
    ///
    /// # Safety
    /// The parts are live for the life of the value. `file` is null when `start` is the whole.
    #[cfg(feature = "vector-fonts")]
    pub(super) unsafe fn vector(
        file: *mut c_void,
        size: u32,
        start: *const u8,
        length: u32,
    ) -> Self {
        Self {
            slot: file.cast(),
            size,
            start: core::slice::from_raw_parts(start, length as usize),
            borrowed: PhantomData,
        }
    }
}

impl FontFile for OpenFile<'_> {
    fn size(&self) -> u32 {
        self.size
    }
    fn read_at(&mut self, offset: u32, bytes: &mut [u8]) -> bool {
        #[cfg(feature = "vector-fonts")]
        {
            let known = self.start.get(offset as usize..);
            if let Some(known) = known.and_then(|start| start.get(..bytes.len())) {
                bytes.copy_from_slice(known);
                return true;
            }
            if self.slot.is_null() {
                return false;
            }
        }
        // SAFETY: the slot holds an open file, see `new` and `vector`.
        unsafe {
            xp_native_sd_file_seek(self.slot, offset) != 0
                && xp_native_sd_file_read(self.slot, bytes.as_mut_ptr(), bytes.len())
                    == bytes.len() as i32
        }
    }
}

struct Engine {
    shaping: UnsafeCell<Shaping<Device>>,
    /// A call that comes back while the engine works must not enter it again.
    busy: Cell<bool>,
}

// SAFETY: `with_engine` uses the fields under the shaping lock only.
unsafe impl Sync for Engine {}

static ENGINE: Engine = Engine {
    shaping: UnsafeCell::new(Shaping::new()),
    busy: Cell::new(false),
};

/// Runs `f` with the shaping lock held. The lock also covers the font files and flash copies
/// that `f` opens, on both tasks in this order.
pub(super) fn with_engine<T>(f: impl FnOnce(&mut Shaping<Device>) -> T) -> Option<T> {
    // SAFETY: the lock keeps the other task out, and `busy` this one.
    unsafe {
        xp_native_shape_lock(true);
        let result = (!ENGINE.busy.replace(true)).then(|| {
            let result = f(&mut *ENGINE.shaping.get());
            ENGINE.busy.set(false);
            result
        });
        xp_native_shape_lock(false);
        result
    }
}
