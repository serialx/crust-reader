#![forbid(unsafe_code)]
//! Read the directory, validate intervals and fill the resident tables.
pub use super::resident::IntervalRegistry;
use super::{
    interval_diagnostic,
    parser::{Allocator, ParsedFont, Reader},
    pool::Resident,
    u32le, Intervals,
};
use crate::font::raw::BmpInterval;
use core::mem;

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
    let mut shaping_offsets = [0; 4];
    for i in 0..count {
        exact(reader, &mut record, 3, u32::from(i), 0)?;
        let parsed = super::style_diagnostic(&record, &mut directory).map_err(|e| {
            R::parse_error(&e, u32::from(record[0]), 0);
            Refused
        })?;
        // style_diagnostic checked that the ID is in 0..4.
        let id = usize::from(parsed.id);
        font.slots[id] = i + 1;
        shaping_offsets[id] = u32le(&record, 28);
        if let Some(s) = font.styles_mut().get_mut(usize::from(i)) {
            s.header = parsed.header;
            s.offsets = parsed.offsets;
        }
    }
    font.hash = directory.hash;
    let (shared, allocator) = (font.shared, font.allocator);
    // The directory hashes in file order, then shaping keys in style order.
    for (id, offset) in shaping_offsets.into_iter().enumerate() {
        if let Some(s) = font.style_mut(id) {
            let i = id as u32;
            let state = load_intervals(s, i, shared, reader)?;
            if let Some(bmp16) = state {
                store_intervals(s, i, bmp16, &allocator, reader)?;
                shared.add(s);
            }
            finish(s, i, &allocator, reader);
            if let Some(key) = shaping_key(reader, offset) {
                font.hash = super::hash(&key.to_le_bytes(), font.hash);
            }
        }
    }
    Ok(())
}
/// CrossPoint 2.1.0 ignores a bad CPSH section without refusing the font.
/// Check the extent against the open file size. The shaper loads the blob later.
fn shaping_key<R: Reader>(reader: &mut R, offset: u32) -> Option<u32> {
    let mut header = [0; 20];
    if offset == 0 {
        return None;
    }
    let available = reader
        .size()
        .checked_sub(offset)?
        .checked_sub(header.len() as u32)?;
    if !reader.seek(offset) || reader.read(&mut header) != header.len() {
        return None;
    }
    let length = u32le(&header, 12);
    if &header[..6] != b"CPSH\x02\0"
        || u32le(&header, 8) == 0
        || !(1..=256 * 1024).contains(&length)
        || length > available
    {
        return None;
    }
    Some(u32le(&header, 16) | 1)
}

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
    allocator: &Allocator,
    reader: &mut R,
) -> Step {
    if !reader.seek(s.offsets[0]) {
        return refuse(reader, 7, i, 0);
    }
    let count = s.header.interval_count;
    if !bmp16 {
        let Some(bytes) = allocator.full_table(s) else {
            return refuse(reader, 10, count, i);
        };
        return exact(reader, bytes, 11, i, 0);
    }
    let Some(table) = allocator.bmp_table(s) else {
        return refuse(reader, 8, i, 0);
    };
    for (j, slot) in table.iter_mut().enumerate() {
        // The first pass checked the records; this pass keeps the values it reads.
        let mut bytes = [0; 12];
        exact(reader, &mut bytes, 9, j as u32, i)?;
        let iv = BmpInterval {
            first: u32le(&bytes, 0) as u16,
            last: u32le(&bytes, 4) as u16,
            offset: u32le(&bytes, 8) as u16,
        };
        slot.write(iv);
    }
    s.intervals_are_bmp16 = true;
    Ok(())
}
fn finish<R: Reader>(s: &mut Resident, i: u32, allocator: &Allocator, reader: &mut R) {
    let (left, right) = (
        s.header.kern_left_entry_count,
        s.header.kern_right_entry_count,
    );
    if left > 0 && right > 0 {
        let blocks = usize::from(left).div_ceil(64) + usize::from(right).div_ceil(64) + 2;
        allocator.kern_index(s, blocks);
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
