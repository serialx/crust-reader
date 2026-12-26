//! SD font loading and content-shared interval ownership over synchronous reads.
use super::{
    interval_diagnostic,
    parser::{ParsedFont, Reader},
    pool::{Free, Resident},
    u32le, Intervals,
};
use crate::font::raw::{BmpInterval, Interval};
use core::{cell::Cell, ffi::c_void, mem, ptr, slice};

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
    fn candidates(&self, count: u32) -> u16 {
        let mut bits = 0;
        for (k, e) in self.0.iter().enumerate() {
            if !e.table.get().is_null() && e.count.get() == count {
                bits |= 1 << k;
            }
        }
        bits
    }
    /// Drop the candidates whose record `index` differs from `iv`.
    fn narrow(&self, bits: &mut u16, index: u32, iv: &Interval) {
        for (k, e) in self.0.iter().enumerate() {
            // SAFETY: A candidate has as many records as the style that is being read.
            if *bits & (1 << k) != 0 && !unsafe { e.holds(index as usize, iv) } {
                *bits &= !(1 << k);
            }
        }
    }
    fn alias(&self, bits: u16, bmp16: bool) -> Option<*const c_void> {
        for (k, e) in self.0.iter().enumerate() {
            if bits & (1 << k) != 0 && e.bmp16.get() == bmp16 {
                e.refs.set(e.refs.get().wrapping_add(1));
                return Some(e.table.get());
            }
        }
        None
    }
    fn add(&self, style: &Resident) {
        if let Some(e) = self.0.iter().find(|e| e.table.get().is_null()) {
            e.table.set(Shared::table_of(style));
            e.count.set(style.header.interval_count);
            e.bmp16.set(style.intervals_are_bmp16);
            e.refs.set(1);
        }
    }
    /// # Safety
    /// The style owns or shares its table and nobody borrows from it.
    pub(super) unsafe fn release(&self, style: &mut Resident, free: Free) {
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

/// The font file was refused; the reader already has the reason.
pub(super) struct Refused;
type Step<T = ()> = Result<T, Refused>;
fn refuse<T, R: Reader>(reader: &mut R, event: u32, a: u32, b: u32) -> Step<T> {
    reader.diagnostic(event, a, b, 0);
    Err(Refused)
}
/// Fill `bytes` or refuse the file with `event`.
fn exact<R: Reader>(reader: &mut R, bytes: &mut [u8], event: u32, a: u32, b: u32) -> Step {
    if reader.read(bytes) == bytes.len() {
        return Ok(());
    }
    refuse(reader, event, a, b)
}
/// Read the directory and all resident tables. After an error `font` still owns
/// what was loaded so far.
pub(super) fn load<R: Reader>(font: &mut ParsedFont<'_>, reader: &mut R) -> Step {
    let mut record = [0; 32];
    exact(reader, &mut record, 1, 0, 0)?;
    let mut directory = super::header_diagnostic(&record).map_err(|e| {
        R::parse_error(&e, 0, 0);
        Refused
    })?;
    let count = directory.style_count;
    if !font.allocate(count) {
        return refuse(
            reader,
            2,
            u32::from(count) * mem::size_of::<Resident>() as u32,
            0,
        );
    }
    for i in 0..count {
        exact(reader, &mut record, 3, u32::from(i), 0)?;
        let parsed = super::style_diagnostic(&record, &mut directory).map_err(|e| {
            R::parse_error(&e, u32::from(record[0]), 0);
            Refused
        })?;
        if let Some(slot) = font.slots.get_mut(usize::from(parsed.id)) {
            *slot = i + 1;
        }
        if let Some(s) = font.styles_mut().get_mut(usize::from(i)) {
            s.header = parsed.header;
            s.offsets = parsed.offsets;
        }
    }
    font.hash = directory.hash;
    let (shared, allocate) = (font.shared, font.allocator.resident);
    for i in 0..4 {
        if let Some(s) = font.style_mut(i as usize) {
            let state = load_intervals(s, i, shared, reader)?;
            if let Some(bmp16) = state {
                store_intervals(s, i, bmp16, allocate, reader)?;
                shared.add(s);
            }
            finish(s, i, allocate, reader);
        }
    }
    Ok(())
}
type Allocate = unsafe extern "C" fn(usize) -> *mut u8;
/// Check every interval record. A table that another font already has is shared;
/// otherwise the result says whether 16-bit records are enough for a new one.
fn load_intervals<R: Reader>(
    s: &mut Resident,
    i: u32,
    shared: &IntervalRegistry,
    reader: &mut R,
) -> Step<Option<bool>> {
    if !reader.seek(s.offsets[0]) {
        return refuse(reader, 4, i, 0);
    }
    let mut state = Intervals {
        previous_last: 0,
        expected_offset: 0,
        bmp16: s.header.glyph_count <= u16::MAX as u32,
    };
    let count = s.header.interval_count;
    let mut candidates = shared.candidates(count);
    for j in 0..count {
        let mut bytes = [0; 12];
        exact(reader, &mut bytes, 5, j, i)?;
        let iv = interval_diagnostic(&bytes, s.header.glyph_count, j, &mut state).map_err(|e| {
            R::parse_error(&e, i, j);
            Refused
        })?;
        shared.narrow(&mut candidates, j, &iv);
    }
    let Some(table) = shared.alias(candidates, state.bmp16) else {
        return Ok(Some(state.bmp16));
    };
    s.intervals_are_bmp16 = state.bmp16;
    if state.bmp16 {
        s.bmp_intervals = table.cast_mut().cast();
    } else {
        s.full_intervals = table.cast_mut().cast();
    }
    reader.diagnostic(6, i, count, count * if state.bmp16 { 6 } else { 12 });
    Ok(None)
}
fn store_intervals<R: Reader>(
    s: &mut Resident,
    i: u32,
    bmp16: bool,
    allocate: Allocate,
    reader: &mut R,
) -> Step {
    if !reader.seek(s.offsets[0]) {
        return refuse(reader, 7, i, 0);
    }
    let count = s.header.interval_count;
    let records = count.max(1) as usize;
    if !bmp16 {
        // SAFETY: Validated count is at most 4096. ParsedFont owns the returned block.
        s.full_intervals = unsafe { allocate(records * 12) }.cast();
        if s.full_intervals.is_null() {
            return refuse(reader, 10, count, i);
        }
        // Three little-endian words in the file are one Interval in memory.
        let table = s.full_intervals.cast::<u8>();
        // SAFETY: the allocation holds count records. Initialize before lending a byte slice.
        let bytes = unsafe {
            ptr::write_bytes(table, 0, count as usize * 12);
            slice::from_raw_parts_mut(table, count as usize * 12)
        };
        return exact(reader, bytes, 11, i, 0);
    }
    // SAFETY: At most 4096 six-byte records. ParsedFont owns the block.
    s.bmp_intervals = unsafe { allocate(records * 6) }.cast();
    if s.bmp_intervals.is_null() {
        return refuse(reader, 8, i, 0);
    }
    for j in 0..count {
        // The first pass checked the records; this pass keeps the values it reads.
        let mut bytes = [0; 12];
        exact(reader, &mut bytes, 9, j, i)?;
        let iv = BmpInterval {
            first: u32le(&bytes, 0) as u16,
            last: u32le(&bytes, 4) as u16,
            offset: u32le(&bytes, 8) as u16,
        };
        // SAFETY: j is below count and this new table is exclusively owned.
        unsafe { s.bmp_intervals.add(j as usize).write(iv) };
    }
    s.intervals_are_bmp16 = true;
    Ok(())
}
fn finish<R: Reader>(s: &mut Resident, i: u32, allocate: Allocate, reader: &mut R) {
    let (left, right) = (
        s.header.kern_left_entry_count,
        s.header.kern_right_entry_count,
    );
    if left > 0 && right > 0 {
        let blocks = usize::from(left).div_ceil(64) + usize::from(right).div_ceil(64) + 2;
        // SAFETY: Both counts are u16. The paired allocator accepts this size.
        s.kern_block_index = unsafe { allocate(blocks * 2) }.cast();
        if s.kern_block_index.is_null() {
            reader.diagnostic(12, i, 0, 0);
        }
    }
    // The style allocation already zeroed the stub.
    s.stub.advance_y = s.header.advance_y;
    s.stub.ascender = i32::from(s.header.ascender);
    s.stub.descender = i32::from(s.header.descender);
    s.stub.is2_bit = s.header.is2_bit;
    s.font = &s.stub;
}
