#![allow(unsafe_code)]
//! Rust-owned load result with process-wide interval sharing.
//! The existing loader remains the only implementation of .cpfont decoding.
use crate::sdfont::{load, pool, Diagnostic};
use core::ptr;

/// Synchronous file positioned at zero. A read returns the actual byte count.
pub trait Reader {
    fn size(&self) -> u32;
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
    pub(super) count: u8,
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
            // SAFETY: only validated slots are populated, and this font owns the array.
            Some(unsafe { &*self.styles.add(usize::from(slot - 1)) })
        }
    }
}
