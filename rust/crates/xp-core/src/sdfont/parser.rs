//! Rust-owned load result with process-wide interval sharing.
//! The existing loader remains the only implementation of .cpfont decoding.
use crate::sdfont::{load, pool, Diagnostic};
use core::{mem, ptr, slice};

/// Synchronous file positioned at zero. A read returns the actual byte count.
pub trait Reader {
    fn seek(&mut self, offset: u32) -> bool;
    fn read(&mut self, bytes: &mut [u8]) -> usize;
    fn diagnostic(&mut self, _: u32, _: u32, _: u32, _: u32) {}
    fn parse_error(_: &Diagnostic, _: u32, _: u32) {}
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct Allocator {
    pub styles: unsafe extern "C" fn(usize) -> *mut u8,
    pub resident: unsafe extern "C" fn(usize) -> *mut u8,
    pub free_styles: unsafe extern "C" fn(*mut u8, usize),
    pub free_resident: unsafe extern "C" fn(*mut u8, bool),
}

pub use load::IntervalRegistry;
/// Stable style buffers with borrowed, process-wide interval sharing.
#[repr(C)]
pub struct ParsedFont<'a> {
    pub(crate) styles: *mut pool::Resident,
    count: u8,
    pub(crate) slots: [u8; 4],
    pub(super) hash: u32,
    pub(super) shared: &'a IntervalRegistry,
    pub(crate) allocator: Allocator,
}
impl<'a> ParsedFont<'a> {
    /// # Safety
    /// Allocators return null or unique, writable, suitably aligned storage for
    /// Resident and resident table types, respectively. Paired frees accept null
    /// and release exactly once; callbacks neither unwind nor reenter. All loads
    /// and drops sharing this registry are serialized; no table loan spans mutation.
    #[inline(never)] // The font file opens before this frame.
    pub unsafe fn load<R: Reader>(
        reader: &mut R,
        allocator: Allocator,
        shared: &'a IntervalRegistry,
    ) -> Option<Self> {
        let mut font = Self {
            styles: ptr::null_mut(),
            count: 0,
            slots: [0; 4],
            hash: 0,
            shared,
            allocator,
        };
        // The reader reports an error first; then Drop releases what was loaded.
        load::load(&mut font, reader).is_ok().then_some(font)
    }
    pub fn content_hash(&self) -> u32 {
        self.hash
    }
    pub fn style_count(&self) -> u8 {
        self.count
    }
    pub fn style(&self, id: u8) -> Option<&pool::Resident> {
        let slot = *self.slots.get(usize::from(id))?;
        if slot == 0 {
            None
        } else {
            Some(unsafe { &*self.styles.add(usize::from(slot - 1)) })
        }
    }
    /// One zeroed record for each style of the file.
    pub(super) fn allocate(&mut self, count: u8) -> bool {
        let bytes = usize::from(count) * mem::size_of::<pool::Resident>();
        // SAFETY: load requires an aligned allocator and the validated style count is at most four.
        let data = unsafe { (self.allocator.styles)(bytes) }.cast::<pool::Resident>();
        if !data.is_null() {
            // SAFETY: Resident contains only integers, raw pointers and booleans.
            unsafe { ptr::write_bytes(data, 0, usize::from(count)) };
            self.styles = data;
            self.count = count;
        }
        !data.is_null()
    }
    pub(super) fn styles_mut(&mut self) -> &mut [pool::Resident] {
        if self.styles.is_null() {
            return &mut [];
        }
        // SAFETY: allocate() wrote `count` records, and this font is their only owner.
        unsafe { slice::from_raw_parts_mut(self.styles, usize::from(self.count)) }
    }
    pub(super) fn style_mut(&mut self, id: usize) -> Option<&mut pool::Resident> {
        let slot = usize::from(*self.slots.get(id)?);
        self.styles_mut().get_mut(slot.checked_sub(1)?)
    }
}
impl Drop for ParsedFont<'_> {
    fn drop(&mut self) {
        let (shared, free) = (self.shared, self.allocator.free_resident);
        for style in self.styles_mut() {
            // SAFETY: no loans survive Drop. Only the last table owner frees shared records.
            unsafe {
                style.free_mini(free);
                shared.release(style, free);
                style.free_ligatures(free);
                free(style.kern_block_index.cast(), true);
            }
        }
        let bytes = usize::from(self.count) * mem::size_of::<pool::Resident>();
        // SAFETY: this is the original allocation and size, or null and zero.
        unsafe { (self.allocator.free_styles)(self.styles.cast(), bytes) };
    }
}
