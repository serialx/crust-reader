//! Banded sleep overlays. The decoder supplies logical packed rows. Only the caller
//! handles files, owns a display source or chooses when to start a transfer.
#![forbid(unsafe_code)]
extern crate alloc;
use crate::{crc32, crc32_extend, image::PackedRow};
use alloc::vec::Vec;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    Memory,
    Geometry,
    Decode,
    Page,
    Io,
    Length,
    Stale,
    Corrupt,
    Order,
}
pub type Result<T> = core::result::Result<T, Error>;

const BAND: usize = 80;
const GROUP: usize = 8;
const HEADER: usize = 32;

#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Key {
    pub width: u16,
    pub height: u16,
    pub orientation: u8,
    pub crop: bool,
    pub path_hash: u64,
    pub size: u32,
    pub modified: u32,
    pub source_crc: u32,
}

impl Key {
    fn validate(&self) -> Result<()> {
        if self.orientation > 3 || !matches!((self.width, self.height), (792, 528) | (800, 480)) {
            return Err(Error::Geometry);
        }
        Ok(())
    }

    pub fn header(&self) -> Result<[u8; HEADER]> {
        self.validate()?;
        let mut bytes = [0; HEADER];
        bytes[..4].copy_from_slice(b"OVLF");
        bytes[4..6].copy_from_slice(&1u16.to_le_bytes());
        bytes[6..8].copy_from_slice(&self.width.to_le_bytes());
        bytes[8..10].copy_from_slice(&self.height.to_le_bytes());
        bytes[10] = self.orientation;
        bytes[11] = self.crop.into();
        bytes[12..20].copy_from_slice(&self.path_hash.to_le_bytes());
        bytes[20..24].copy_from_slice(&self.size.to_le_bytes());
        bytes[24..28].copy_from_slice(&self.modified.to_le_bytes());
        bytes[28..].copy_from_slice(&self.source_crc.to_le_bytes());
        Ok(bytes)
    }

    fn stride(self) -> usize {
        self.width as usize / 8
    }

    pub fn logical(self) -> (usize, usize) {
        let (w, h) = (self.width as usize, self.height as usize);
        if self.orientation & 1 == 0 {
            (h, w)
        } else {
            (w, h)
        }
    }

    fn physical(self, x: usize, y: usize) -> (usize, usize) {
        let (w, h) = (self.width as usize, self.height as usize);
        match self.orientation {
            0 => (y, h - 1 - x),
            1 => (w - 1 - x, h - 1 - y),
            2 => (w - 1 - y, x),
            _ => (x, y),
        }
    }
}

fn bytes(size: usize) -> Result<Vec<u8>> {
    let mut data = Vec::new();
    data.try_reserve_exact(size).map_err(|_| Error::Memory)?;
    data.resize(size, 0);
    Ok(data)
}

fn blocks(rows: usize, stride: usize, group: usize) -> Result<Vec<Vec<u8>>> {
    let mut v = Vec::new();
    v.try_reserve_exact(rows.div_ceil(group))
        .map_err(|_| Error::Memory)?;
    for first in (0..rows).step_by(group) {
        v.push(bytes((rows - first).min(group) * stride)?);
    }
    Ok(v)
}

/// Only one logical row plus the selected physical rows is live during decode.
pub struct Slice {
    key: Key,
    first: usize,
    rows: usize,
    groups: Vec<Vec<u8>>,
    pending: Option<usize>,
    levels: Vec<u8>,
    mask: Vec<u8>,
}

impl Slice {
    pub fn dimensions(&self) -> (usize, usize) {
        self.key.logical()
    }

    /// Separate second loan for the packed PNG mask callback.
    pub fn coverage(&mut self) -> &mut [u8] {
        &mut self.mask
    }

    pub fn row(&mut self, y: i32) -> Option<PackedRow<'_>> {
        self.flush();
        if !(0..self.key.logical().1 as i32).contains(&y) {
            return None;
        }
        self.pending = Some(y as usize);
        self.mask.fill(0);
        Some(PackedRow {
            levels: &mut self.levels,
            coverage: Some(&mut self.mask),
        })
    }

    fn flush(&mut self) {
        let Some(y) = self.pending.take() else { return };
        let (width, _) = self.key.logical();
        // A portrait slice is a run of logical columns. Visit each pixel
        // only once across all slices, even when selection reverses x.
        let end = self.first + self.rows;
        let columns = match self.key.orientation {
            0 => width - end..width - self.first,
            2 => self.first..end,
            _ => {
                if !(self.first..end).contains(&self.key.physical(0, y).1) {
                    return;
                }
                0..width
            }
        };
        for x in columns {
            if self.mask[x / 8] & (128 >> (x % 8)) == 0 {
                continue;
            }
            let (px, py) = self.key.physical(x, y);
            let row = py - self.first;
            let i = 3 * ((row % GROUP) * self.key.stride() + px / 8);
            let dst = &mut self.groups[row / GROUP][i..i + 3];
            let bit = 128 >> (px % 8);
            let level = self.levels[x / 4] >> (6 - 2 * (x % 4));
            dst[0] |= bit;
            if level & 1 != 0 {
                dst[1] |= bit;
            }
            if level & 2 != 0 {
                dst[2] |= bit;
            }
        }
    }
}

/// Caller budgets the slice payload after reserving decoder, row, block
/// descriptors and IO space. Append only to an unpublished temporary file.
pub fn convert(
    key: Key,
    budget: usize,
    mut decode: impl FnMut(&mut Slice) -> Result<()>,
    mut append: impl FnMut(&[u8]) -> Result<()>,
) -> Result<usize> {
    let header = key.header()?;
    let height = key.height as usize;
    let stride = key.stride() * 3;
    let limit = (budget / stride).min(height);
    if limit == 0 {
        return Err(Error::Memory);
    }
    let passes = height.div_ceil(limit);
    let rows = height.div_ceil(passes);
    let width = key.logical().0;
    let mut crc = crc32(&header);
    append(&header)?;
    for first in (0..height).step_by(rows) {
        let count = rows.min(height - first);
        let mut slice = Slice {
            key,
            first,
            rows: count,
            groups: blocks(count, stride, GROUP)?,
            pending: None,
            levels: bytes(width.div_ceil(4))?,
            mask: bytes(width.div_ceil(8))?,
        };
        decode(&mut slice)?;
        slice.flush();
        for group in slice.groups {
            crc = crc32_extend(crc, &group);
            append(&group)?;
        }
    }
    append(&crc.to_le_bytes())?;
    Ok(passes)
}

#[derive(Clone, Copy, Debug)]
pub enum Pass {
    Base,
    Low,
    High,
    /// Absolute high output plus the relative high mask population for X4.
    MixedHigh,
    RelativeLow,
    RelativeHigh,
}

pub struct Plane {
    key: Key,
    bands: Vec<Vec<u8>>,
    relative: bool,
}

/// A successful read owns a complete plane before any panel callback.
/// On any error the partially modified buffer is dropped.
pub struct Ready(Plane, u32);

impl Plane {
    pub fn capture(
        key: Key,
        mut fill: impl FnMut(usize, usize, &mut [u8]) -> Result<()>,
    ) -> Result<Self> {
        key.validate()?;
        let mut bands = blocks(key.height as usize, key.stride(), BAND)?;
        for (index, dst) in bands.iter_mut().enumerate() {
            fill(index * BAND, dst.len() / key.stride(), dst)?;
        }
        // blocks already allocated exactly these validated row lengths.
        Ok(Self {
            key,
            bands,
            relative: false,
        })
    }

    /// Move a captured bitmap into the painter. No second screen, even
    /// temporarily. A full-sized final X3 block can also hold the IO group.
    pub fn from_bands(key: Key, mut bands: Vec<Vec<u8>>) -> Result<Self> {
        key.validate()?;
        let height = key.height as usize;
        if bands.len() != height.div_ceil(BAND) {
            return Err(Error::Page);
        }
        for (i, b) in bands.iter_mut().enumerate() {
            let used = (height - i * BAND).min(BAND) * key.stride();
            let full = BAND * key.stride();
            if b.len() != used && b.len() != full {
                return Err(Error::Page);
            }
            if b.capacity() == full {
                b.resize(full, 0);
            } else if b.capacity() != used {
                return Err(Error::Memory);
            }
        }
        Ok(Self {
            key,
            bands,
            relative: false,
        })
    }

    pub fn compose(
        mut self,
        pass: Pass,
        len: usize,
        mut read: impl FnMut(&mut [u8]) -> Result<()>,
    ) -> Result<Ready> {
        let key = self.key;
        if len != HEADER + 3 * key.stride() * key.height as usize + 4 {
            return Err(Error::Length);
        }
        let mut header = [0; HEADER];
        read(&mut header)?;
        if header != key.header()? {
            return Err(Error::Stale);
        }
        // Relative masks have no page information. Only other masks can follow.
        let relative = matches!(pass, Pass::RelativeLow | Pass::RelativeHigh);
        if self.relative && !relative {
            return Err(Error::Order);
        }
        self.relative = relative;
        let mut crc = crc32(&header);
        let mut ones = 0;
        let group = GROUP * key.stride();
        let (last, rest) = self.bands.split_last_mut().ok_or(Error::Page)?;
        let tail = key.height as usize - rest.len() * BAND;
        let (last, spare) = last.split_at_mut(tail * key.stride());
        let mut allocated;
        let buf = if spare.len() >= 3 * group {
            spare
        } else {
            allocated = bytes(3 * group)?;
            &mut allocated[..]
        };
        for band in rest
            .iter_mut()
            .map(Vec::as_mut_slice)
            .chain(core::iter::once(last))
        {
            for out in band.chunks_mut(group) {
                let src = &mut buf[..3 * out.len()];
                read(src)?;
                crc = crc32_extend(crc, src);
                for (b, &[mask, lo, hi]) in out.iter_mut().zip(src.as_chunks::<3>().0) {
                    let picture = match pass {
                        Pass::Low => lo,
                        Pass::High => hi,
                        Pass::MixedHigh => {
                            ones += ((lo ^ hi) & mask).count_ones();
                            hi
                        }
                        Pass::Base => lo & hi,
                        Pass::RelativeLow => lo & !hi,
                        Pass::RelativeHigh => lo ^ hi,
                    };
                    *b = (if relative { 0 } else { *b & !mask }) | (picture & mask);
                }
            }
        }
        let mut check = [0; 4];
        read(&mut check)?;
        if crc != u32::from_le_bytes(check) {
            return Err(Error::Corrupt);
        }
        Ok(Ready(self, ones))
    }
}

impl Ready {
    pub fn relative_ones(&self) -> u32 {
        self.1
    }

    pub fn band(&self, first: usize, count: usize) -> Result<&[u8]> {
        let stride = self.0.key.stride();
        let b = self.0.bands.get(first / BAND).ok_or(Error::Geometry)?;
        let start = first % BAND;
        if count == 0 || count > BAND || first + count > self.0.key.height as usize {
            return Err(Error::Geometry);
        }
        b.get(start * stride..(start + count) * stride)
            .ok_or(Error::Geometry)
    }

    pub fn reuse(self) -> Plane {
        self.0
    }
}

/// The PNG signature and IHDR have already been probed. Read only chunk
/// boundaries. Each read after the first includes the previous chunk's CRC.
pub fn fingerprint(size: u32, mut read: impl FnMut(u32, &mut [u8]) -> Result<()>) -> Result<u32> {
    let mut bytes = [0; 12];
    let mut offset = 8;
    let mut start = 4;
    let mut crc = 0;
    let mut image = false;
    loop {
        read(offset, &mut bytes[start..])?;
        crc = crc32_extend(crc, &bytes[start..]);
        let len = u32::from_be_bytes(bytes[4..8].try_into().unwrap());
        offset = offset
            .checked_add(12 - start as u32)
            .and_then(|v| v.checked_add(len))
            .filter(|v| *v <= size.saturating_sub(4))
            .ok_or(Error::Length)?;
        if &bytes[8..] == b"IEND" {
            if !image || len != 0 {
                return Err(Error::Decode);
            }
            read(offset, &mut bytes[..4])?;
            return Ok(crc32_extend(crc, &bytes[..4]));
        }
        image |= &bytes[8..] == b"IDAT";
        start = 0;
    }
}
