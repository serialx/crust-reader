#![allow(unsafe_code)]
// SAFETY(unsafe_code): Owns the allocator-backed Resident arrays shared with the native glyph and cache APIs.
//! The parser validates the record counts before allocating, and lends each
//! new table exclusively until it has read all its records.
use super::{
    parser::{Allocator, ParsedFont},
    pool::{self, Free, Resident},
};
use crate::font::raw::{BmpInterval, Interval};
use core::{
    cell::Cell,
    ffi::c_void,
    mem::{self, MaybeUninit},
    ptr, slice,
};

/// One interval table that fonts with equal content use together.
#[repr(C)]
struct Shared {
    table: Cell<*const c_void>,
    count: Cell<u32>,
    bmp16: Cell<bool>,
    refs: Cell<u16>,
}
impl Shared {
    const fn new() -> Self {
        Self {
            table: Cell::new(ptr::null()),
            count: Cell::new(0),
            bmp16: Cell::new(false),
            refs: Cell::new(0),
        }
    }
    fn table_of(style: &Resident) -> *const c_void {
        if style.intervals_are_bmp16 {
            style.bmp_intervals.cast()
        } else {
            style.full_intervals.cast()
        }
    }
    /// # Safety
    /// The table is live and has more than `index` records.
    unsafe fn holds(&self, index: usize, iv: &Interval) -> bool {
        let table = self.table.get();
        let (first, last, offset) = if self.bmp16.get() {
            // SAFETY: The candidate is live, in bounds and has this representation.
            let r = unsafe { &*table.cast::<BmpInterval>().add(index) };
            (r.first.into(), r.last.into(), r.offset.into())
        } else {
            // SAFETY: The candidate is live, in bounds and has this representation.
            let r = unsafe { &*table.cast::<Interval>().add(index) };
            (r.first, r.last, r.offset)
        };
        first == iv.first && last == iv.last && offset == iv.offset
    }
}
/// One registry per process; loads and drops are serialized by its owner.
#[repr(transparent)]
pub struct IntervalRegistry([Shared; 16]);
impl Default for IntervalRegistry {
    fn default() -> Self {
        Self::new()
    }
}
impl IntervalRegistry {
    pub const fn new() -> Self {
        Self([const { Shared::new() }; 16])
    }
    /// Entries that can hold the same table as a new style; one bit for each.
    pub(super) fn candidates(&self, count: u32) -> u16 {
        let mut bits = 0;
        for (k, e) in self.0.iter().enumerate() {
            if !e.table.get().is_null() && e.count.get() == count {
                bits |= 1 << k;
            }
        }
        bits
    }
    /// Drop the candidates whose record `index` differs from `iv`.
    pub(super) fn narrow(&self, bits: &mut u16, index: u32, iv: &Interval) {
        for (k, e) in self.0.iter().enumerate() {
            // SAFETY: A candidate has as many records as the style that is being read.
            if *bits & (1 << k) != 0 && !unsafe { e.holds(index as usize, iv) } {
                *bits &= !(1 << k);
            }
        }
    }
    pub(super) fn alias(&self, bits: u16, bmp16: bool) -> Option<*const c_void> {
        for (k, e) in self.0.iter().enumerate() {
            if bits & (1 << k) != 0 && e.bmp16.get() == bmp16 {
                e.refs.set(e.refs.get().wrapping_add(1));
                return Some(e.table.get());
            }
        }
        None
    }
    pub(super) fn add(&self, style: &Resident) {
        if let Some(e) = self.0.iter().find(|e| e.table.get().is_null()) {
            e.table.set(Shared::table_of(style));
            e.count.set(style.header.interval_count);
            e.bmp16.set(style.intervals_are_bmp16);
            e.refs.set(1);
        }
    }
    /// # Safety
    /// The style owns or shares its table and nobody borrows from it.
    unsafe fn release(&self, style: &mut Resident, free: Free) {
        let table = Shared::table_of(style);
        let mut last = true;
        if let Some(e) = self
            .0
            .iter()
            .find(|e| !table.is_null() && e.table.get() == table)
        {
            let refs = e.refs.get().wrapping_sub(1);
            e.refs.set(refs);
            last = refs == 0;
            if last {
                e.table.set(ptr::null());
            }
        }
        if last {
            // SAFETY: Only the last owner frees the table. The other pointer is null.
            unsafe {
                free(style.full_intervals.cast(), true);
                free(style.bmp_intervals.cast(), true);
            }
        }
        style.full_intervals = ptr::null_mut();
        style.bmp_intervals = ptr::null_mut();
    }
}

impl ParsedFont<'_> {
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

impl Allocator {
    /// Full-width little-endian records have the same representation on card and in RAM.
    pub(super) fn full_table<'a>(&self, style: &'a mut Resident) -> Option<&'a mut [u8]> {
        let count = style.header.interval_count as usize;
        let bytes = count * mem::size_of::<Interval>();
        // SAFETY: load requires aligned memory for at most 4096 intervals.
        let table = unsafe { (self.resident)(bytes.max(mem::size_of::<Interval>())) };
        if table.is_null() {
            return None;
        }
        style.full_intervals = table.cast();
        // SAFETY: initialize the new allocation before lending its bytes to Reader.
        unsafe { ptr::write_bytes(table, 0, bytes) };
        // SAFETY: the style owns this allocation for the entire exclusive borrow.
        Some(unsafe { slice::from_raw_parts_mut(table, bytes) })
    }

    pub(super) fn bmp_table<'a>(
        &self,
        style: &'a mut Resident,
    ) -> Option<&'a mut [MaybeUninit<BmpInterval>]> {
        let count = style.header.interval_count as usize;
        let bytes = count.max(1) * mem::size_of::<BmpInterval>();
        // SAFETY: load requires aligned memory for at most 4096 BMP records.
        let table = unsafe { (self.resident)(bytes) };
        if table.is_null() {
            return None;
        }
        style.bmp_intervals = table.cast();
        // SAFETY: this exclusive borrow covers only allocated, uninitialized slots.
        Some(unsafe { slice::from_raw_parts_mut(table.cast(), count) })
    }

    pub(super) fn kern_index(&self, style: &mut Resident, blocks: usize) {
        // SAFETY: both entry counts are u16. The style owns the index until Drop.
        style.kern_block_index = unsafe { (self.resident)(blocks * 2) }.cast();
    }
}
