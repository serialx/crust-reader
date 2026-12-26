//! Read-only bitmap sources. Miss recovery may mutate the owner only after the loan ends.
use crate::font::raw::{FontData, Glyph};
use core::{
    ptr,
    sync::atomic::{AtomicU32, Ordering},
};

/// Borrowed layout of font::cache::Entry, including the offset used during extraction.
#[repr(C)]
pub struct PageEntry {
    pub glyph_index: u32,
    pub buffer_offset: u32,
    pub aligned_offset: u32,
}
/// Borrowed layout of font::cache::Slot without copying its lookup table.
#[repr(C)]
pub struct PageSlot {
    pub buffer: *const u8,
    pub font: *const FontData,
    pub entries: *const PageEntry,
    pub count: u16,
}
/// Rebuild after generation changes, including Rust font-cache prewarm/clear.
/// Existing table-generation ownership is serialized; the atomic is not a lock.
#[repr(C)]
pub struct BitmapSource {
    pub generation: *const AtomicU32,
    pub captured_generation: u32,
    pub font: *const FontData,
    pub glyph_count: u32,
    pub bitmap_len: u32,
    pub slots: *const PageSlot,
    pub slot_count: u32,
    /// Address of overflow_[0].glyph; entries need not be contiguous Glyphs.
    pub overflow_first: *const Glyph,
    pub overflow_stride: u32,
    pub overflow_count: u32,
}
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Bitmap {
    pub data: *const u8,
    pub len: u32,
}
impl BitmapSource {
    /// # Safety
    /// The generation pointer is live and aligned. If the generation matches,
    /// all descriptors, font tables, slots and byte ranges must be live and
    /// immutable for the loan. Each slot's offsets and glyph lengths must fit its
    /// buffer (the page-slot view has no length field). Slot entries are sorted.
    /// Every mutation invalidates generation before reuse; no callback, mutation,
    /// or concurrent access is permitted until the returned bytes are consumed.
    /// A stale view is rejected before font/glyph pointers are dereferenced.
    pub unsafe fn resolve(&self, glyph: *const Glyph) -> Option<Bitmap> {
        unsafe { self.resolve_record(glyph.cast()) }
    }

    /// # Safety
    /// Same loan as resolve. The record layout is selected by the source font.
    #[inline]
    #[optimize(speed)]
    pub unsafe fn resolve_record(&self, glyph: *const core::ffi::c_void) -> Option<Bitmap> {
        if self.generation.is_null()
            || unsafe { (*self.generation).load(Ordering::Relaxed) } != self.captured_generation
        {
            return None;
        }
        if self.font.is_null() || glyph.is_null() {
            return None;
        }
        let font = unsafe { &*self.font };
        if font.vector_bitmap_handler.is_some() {
            return None;
        }
        if !self.overflow_first.is_null() && self.overflow_stride != 0 {
            if let Some(offset) = (glyph as usize).checked_sub(self.overflow_first as usize) {
                if offset % self.overflow_stride as usize == 0
                    && offset / (self.overflow_stride as usize) < self.overflow_count as usize
                {
                    return None;
                }
            }
        }
        let (base, stride) = if !font.compact {
            (font.glyph as usize, core::mem::size_of::<Glyph>())
        } else {
            (
                font.glyph as usize,
                core::mem::size_of::<crate::font::raw::BuiltinGlyph>(),
            )
        };
        let offset = (glyph as usize).checked_sub(base)?;
        if base == 0 || offset % stride != 0 {
            return None;
        }
        let index = offset / stride;
        if index >= self.glyph_count as usize {
            return None;
        }
        let direct = font.groups.is_null() || font.group_count == 0;
        // A compact page hit carries its length in the entry. All other
        // views need the extent only, never the bearings or advance.
        let (start, len) = if direct || !font.compact {
            // SAFETY: generation and the exact record bounds were checked above.
            let g = unsafe { font.decode(glyph) };
            let len =
                (u32::from(g.width) * u32::from(g.height) * (if font.is2_bit { 2 } else { 1 }))
                    .div_ceil(8);
            (g.data_offset, len)
        } else {
            (0, 0)
        };
        if direct {
            let end = start.checked_add(len)?;
            if end > self.bitmap_len || font.bitmap.is_null() {
                return None;
            }
            return Some(Bitmap {
                data: unsafe { font.bitmap.add(start as usize) },
                len,
            });
        }
        if self.slots.is_null() {
            return None;
        }
        let slots = unsafe { core::slice::from_raw_parts(self.slots, self.slot_count as usize) };
        for slot in slots {
            if slot.font != self.font || slot.count == 0 {
                continue;
            }
            if slot.entries.is_null() {
                return None;
            }
            let entries =
                unsafe { core::slice::from_raw_parts(slot.entries, usize::from(slot.count)) };
            let i = entries.partition_point(|e| e.glyph_index < index as u32);
            let e = entries.get(i)?;
            if e.glyph_index != index as u32 || e.buffer_offset == u32::MAX || slot.buffer.is_null()
            {
                return None;
            }
            return Some(Bitmap {
                data: unsafe { slot.buffer.add(e.buffer_offset as usize) },
                len: if font.compact { e.aligned_offset } else { len },
            });
        }
        None
    }
}
impl Bitmap {
    pub const MISS: Self = Self {
        data: ptr::null(),
        len: 0,
    };
}
