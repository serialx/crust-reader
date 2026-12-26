//! Packed rows of one decoded picture and the button hints over them.
//!
//! The rows live in small chunks, because a full page does not fit in one block after
//! reading a book. Frames and detached rows hold the page through a raw pointer, so its
//! callbacks have C signatures. The render lock serializes every call.
extern crate alloc;
use alloc::{boxed::Box, vec::Vec};
use core::{
    ffi::c_void,
    ptr::{self, NonNull},
    slice,
};
use xp_core::{glyph::GlyphTarget, image::frame::Target};

type Raw = *mut c_void;
const CHUNK: usize = 8192;
const CHUNKS: usize = 16;
/// Bytes at the right end of each panel row. The hints of every theme fit there.
const EDGE: usize = 8;

/// The numbers are those of `xp_viewer_packed_rows`.
#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Packing {
    /// Two bits per pixel.
    Levels,
    /// One bit per pixel: only white is set.
    Paper,
    /// Five pixels in twelve bits. Zero is untouched paper, 1 to 3 are ink and 4 is white over ink.
    Scaled,
}

impl Packing {
    fn stride(self, width: usize) -> usize {
        match self {
            Self::Levels => width.div_ceil(4),
            Self::Paper => width.div_ceil(8),
            Self::Scaled => (width.div_ceil(5) * 12).div_ceil(8),
        }
    }
}

/// Logical position and size. The page is inside the screen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Area {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

pub(crate) struct Page {
    area: Area,
    pub gray: bool,
    pub absolute: bool,
    packing: Packing,
    panel_rows: u16,
    stride: usize,
    rows_per_chunk: usize,
    header: usize,
    filled: usize,
    complete: bool,
    /// `chunk_rows` gives the length, so a chunk costs one word.
    chunks: [Option<NonNull<u8>>; CHUNKS],
    edges: [Option<NonNull<u8>>; 3],
}

fn reserve<T>(count: usize) -> Option<Vec<T>> {
    let mut data = Vec::new();
    data.try_reserve_exact(count).ok()?;
    Some(data)
}
fn block(len: usize) -> Option<NonNull<u8>> {
    let mut data = reserve::<u8>(len)?;
    data.resize(len, 0);
    NonNull::new(Box::into_raw(data.into_boxed_slice()).cast())
}
/// # Safety
/// `data` is from `block(len)` and nothing else uses it.
unsafe fn free(data: Option<NonNull<u8>>, len: usize) {
    if let Some(data) = data {
        drop(Box::from_raw(ptr::slice_from_raw_parts_mut(
            data.as_ptr(),
            len,
        )));
    }
}

impl Drop for Page {
    fn drop(&mut self) {
        for (i, chunk) in self.chunks.into_iter().enumerate() {
            unsafe { free(chunk, self.chunk_rows(i) * self.stride) }
        }
        for edge in self.edges {
            unsafe { free(edge, self.edge_bytes()) }
        }
    }
}

impl Page {
    /// None: the area is not on the screen, or a block was refused.
    /// The target is the empty panel target of the whole screen.
    pub(crate) fn new(
        target: &GlyphTarget,
        area: Area,
        gray: bool,
        absolute: bool,
        packing: Packing,
    ) -> Option<Box<Self>> {
        let mut owner = reserve(1)?;
        let (width, height) = screen(target);
        let Area { x, y, .. } = area;
        if target.rows != target.height
            || target.origin_y != 0
            || target.plane != 0
            || target.absolute != 0
            || x < 0
            || y < 0
            || !(1..=width.saturating_sub(x)).contains(&area.width)
            || !(1..=height.saturating_sub(y)).contains(&area.height)
        {
            return None;
        }
        let stride = packing.stride(area.width as usize);
        let rows_per_chunk = CHUNK / stride;
        if rows_per_chunk == 0 || (area.height as usize).div_ceil(rows_per_chunk) > CHUNKS {
            return None;
        }
        owner.push(Self {
            area,
            gray,
            absolute: gray && absolute,
            packing,
            panel_rows: u16::try_from(target.height).ok()?,
            stride,
            rows_per_chunk,
            header: 0,
            filled: 0,
            complete: false,
            chunks: [None; CHUNKS],
            edges: [None; 3],
        });
        // One element in a block of the same size.
        let mut page =
            unsafe { Box::from_raw(Box::into_raw(owner.into_boxed_slice()).cast::<Self>()) };
        for i in 0..(area.height as usize).div_ceil(rows_per_chunk) {
            page.chunks[i] = Some(block(page.chunk_rows(i) * stride)?);
        }
        Some(page)
    }

    fn chunk_rows(&self, chunk: usize) -> usize {
        (self.area.height as usize)
            .saturating_sub(chunk * self.rows_per_chunk)
            .min(self.rows_per_chunk)
    }
    fn edge_bytes(&self) -> usize {
        usize::from(self.panel_rows) * EDGE
    }
    fn chunk(&self, i: usize) -> &[u8] {
        self.chunks[i].map_or(&[], |data| unsafe {
            slice::from_raw_parts(data.as_ptr(), self.chunk_rows(i) * self.stride)
        })
    }
    fn chunk_mut(&mut self, i: usize) -> &mut [u8] {
        let len = self.chunk_rows(i) * self.stride;
        self.chunks[i].map_or(&mut [], |data| unsafe {
            slice::from_raw_parts_mut(data.as_ptr(), len)
        })
    }
    fn row(&mut self, line: usize) -> &mut [u8] {
        let (rows, stride) = (self.rows_per_chunk, self.stride);
        &mut self.chunk_mut(line / rows)[line % rows * stride..][..stride]
    }

    /// One call of the picture decoder: 0 opens, 1 writes, 2 closes. The data are two
    /// little-endian dimensions, then packed 2-bit rows. A write can span rows or split one.
    pub(crate) fn stream(&mut self, op: u32, mut bytes: &[u8]) -> bool {
        let (width, height) = (self.area.width as usize, self.area.height as usize);
        let row_bytes = width.div_ceil(4);
        match op {
            0 => {
                self.filled = 0;
                self.header = 0;
                self.complete = false;
            }
            1 if self.header < 2 => {
                let expected = if self.header == 0 { width } else { height };
                if bytes.len() != 2
                    || usize::from(u16::from_le_bytes([bytes[0], bytes[1]])) != expected
                {
                    return false;
                }
                self.header += 1;
            }
            1 => {
                if bytes.len() > row_bytes * height - self.filled {
                    return false;
                }
                while !bytes.is_empty() {
                    let offset = self.filled % row_bytes;
                    let (part, rest) = bytes.split_at((row_bytes - offset).min(bytes.len()));
                    let paper = self.packing == Packing::Paper;
                    let row = self.row(self.filled / row_bytes);
                    if paper {
                        if offset == 0 {
                            row.fill(0);
                        }
                        for x in offset * 4..((offset + part.len()) * 4).min(width) {
                            if (part[x / 4 - offset] >> (6 - x % 4 * 2)) & 3 == 3 {
                                row[x / 8] |= 0x80 >> (x % 8);
                            }
                        }
                    } else {
                        row[offset..][..part.len()].copy_from_slice(part);
                    }
                    self.filled += part.len();
                    bytes = rest;
                }
            }
            2 => {
                self.complete = self.header == 2 && self.filled == row_bytes * height;
                return self.complete;
            }
            _ => {
                self.complete = false;
                return false;
            }
        }
        true
    }

    /// Fill the page from a source with the same size, one packed 2-bit row at a time.
    pub(crate) fn rows<E>(
        &mut self,
        top_down: bool,
        mut next: impl FnMut(&mut [u8]) -> Result<(), E>,
    ) -> Result<(), E> {
        let height = self.area.height as usize;
        for i in 0..height {
            next(self.row(if top_down { i } else { height - 1 - i }))?;
        }
        self.complete = true;
        Ok(())
    }

    /// Fill the page with single pixels of a source with another size. The page starts white.
    pub(crate) fn pixels<E>(
        &mut self,
        read: impl FnOnce(&mut Self) -> Result<(), E>,
    ) -> Result<(), E> {
        let paper = if self.packing == Packing::Scaled {
            0
        } else {
            0xff
        };
        for i in 0..CHUNKS {
            self.chunk_mut(i).fill(paper);
        }
        read(self)?;
        self.complete = true;
        Ok(())
    }

    /// Store the level of one screen pixel inside the page.
    pub(crate) fn set(&mut self, x: i32, y: i32, level: u8) {
        let column = (x - self.area.x) as usize;
        let scaled = self.packing == Packing::Scaled;
        let row = self.row((y - self.area.y) as usize);
        if scaled {
            const WEIGHT: [u32; 5] = [1, 5, 25, 125, 625];
            let (group, place) = (column / 5, WEIGHT[column % 5]);
            let shift = (group & 1) * 4;
            let data = &mut row[group * 3 / 2..][..2];
            let word = u32::from(u16::from_le_bytes([data[0], data[1]]));
            let old = ((word >> shift) & 0xfff) / place % 5;
            let digit = match level {
                0..3 => u32::from(level) + 1,
                _ if old != 0 => 4,
                _ => 0,
            };
            let next = word
                .wrapping_add((digit * place) << shift)
                .wrapping_sub((old * place) << shift);
            data.copy_from_slice(&(next as u16).to_le_bytes());
            return;
        }
        let shift = 6 - 2 * (column % 4);
        let byte = &mut row[column / 4];
        *byte = (*byte & !(3 << shift)) | (level << shift);
    }

    /// Black and white rows for an inverted panel. Only level 3 is paper.
    pub(crate) fn flatten_inverted(&mut self) {
        for i in 0..CHUNKS {
            for byte in self.chunk_mut(i) {
                *byte = !((*byte >> 1 & *byte & 0x55) * 3);
            }
        }
    }

    pub(crate) fn complete(&self) -> bool {
        self.complete
    }

    /// The same number for the same picture at the same place. Only this program compares it.
    pub(crate) fn generation(&self, orientation: u8) -> u32 {
        let Area {
            x,
            y,
            width,
            height,
        } = self.area;
        let mut crc = 0;
        for value in [x, y, width, height, orientation.into()] {
            crc = xp_core::crc32_extend(crc, &value.to_le_bytes());
        }
        (0..CHUNKS).fold(crc, |crc, i| xp_core::crc32_extend(crc, self.chunk(i)))
    }

    /// Paint the picture without the hints. Pass 0 is black and white, 1 LSB and 2 MSB.
    /// # Safety
    /// `target.buffer` holds `buffer_len` bytes that nothing else uses.
    pub(crate) unsafe fn image(&self, target: &GlyphTarget, pass: u8) {
        let paper = if pass == 0 || self.absolute { 0xff } else { 0 };
        ptr::write_bytes(target.buffer, paper, target.buffer_len as usize);
        let image = Target {
            data: target.buffer,
            len: target.buffer_len as usize,
            stride: target.stride,
            origin: target.origin_y,
            rows: target.rows,
            width: target.width,
            height: target.height,
            mode: pass,
            orientation: target.orientation,
            absolute: (self.absolute && pass != 0).into(),
        };
        for i in 0..(self.area.height as usize).div_ceil(self.rows_per_chunk) {
            crate::image::xp_viewer_packed_rows(
                &image,
                self.area.x,
                self.area.y + (i * self.rows_per_chunk) as i32,
                self.area.width,
                self.chunk_rows(i) as i32,
                self.chunk(i).as_ptr(),
                self.packing as u8,
            );
        }
    }

    /// Paint the picture and the captured hints of this pass.
    /// # Safety
    /// As `image`.
    pub(crate) unsafe fn paint(&self, target: &GlyphTarget, pass: u8) {
        self.image(target, pass);
        let Some(Some(edge)) = self.edges.get(usize::from(pass)) else {
            return;
        };
        let edge = slice::from_raw_parts(edge.as_ptr(), self.edge_bytes());
        let band = slice::from_raw_parts_mut(target.buffer, target.buffer_len as usize);
        let rows = edge
            .as_chunks::<EDGE>()
            .0
            .iter()
            .skip(target.origin_y as usize);
        for (row, hints) in band.chunks_exact_mut(target.stride as usize).zip(rows) {
            if let Some(end) = row.last_chunk_mut::<EDGE>() {
                *end = *hints;
            }
        }
    }

    /// Room for the end of every panel row in one pass.
    fn edge(&mut self, pass: u8) -> Option<NonNull<u8>> {
        let bytes = self.edge_bytes();
        let slot = self.edges.get_mut(usize::from(pass))?;
        let old = core::mem::replace(slot, block(bytes));
        let new = *slot;
        unsafe { free(old, bytes) };
        new
    }
}

/// Logical width and height of the screen behind a panel target.
pub(crate) fn screen(target: &GlyphTarget) -> (i32, i32) {
    if target.orientation & 1 == 0 {
        (target.height, target.width)
    } else {
        (target.width, target.height)
    }
}

/// The sink of the picture decoders.
#[export_name = "xp_viewer_page_write"]
pub(crate) unsafe extern "C" fn write(page: Raw, op: u32, bytes: *const u8, len: usize) -> bool {
    let bytes = if len == 0 {
        &[]
    } else {
        slice::from_raw_parts(bytes, len)
    };
    (*page.cast::<Page>()).stream(op, bytes)
}
#[path = "hints.rs"]
mod hints;

/// Frozen hint painter used by the host differential test.
#[cfg(feature = "app-test")]
#[export_name = "xp_viewer_page_image"]
pub(crate) unsafe extern "C" fn image(page: *const c_void, target: &GlyphTarget, pass: u8) {
    (*page.cast::<Page>()).image(target, pass)
}
/// Null: no memory.
#[cfg(feature = "app-test")]
#[export_name = "xp_viewer_page_edge"]
pub(crate) unsafe extern "C" fn edge(page: Raw, pass: u8) -> *mut u8 {
    (*page.cast::<Page>())
        .edge(pass)
        .map_or(ptr::null_mut(), NonNull::as_ptr)
}
/// The black and white page below a popup.
#[export_name = "xp_viewer_page_logical"]
pub(crate) unsafe extern "C" fn logical(page: Raw, target: &GlyphTarget) -> bool {
    (*page.cast::<Page>()).paint(target, 0);
    true
}
#[export_name = "xp_viewer_page_release"]
pub(crate) unsafe extern "C" fn release(page: Raw) {
    drop(Box::from_raw(page.cast::<Page>()))
}

/// The page for the hint check in test/text_golden/retained.
#[cfg(feature = "app-test")]
#[no_mangle]
unsafe extern "C" fn xp_test_viewer_page(
    target: &GlyphTarget,
    area: &[i32; 4],
    gray: bool,
    absolute: bool,
    packing: u8,
) -> Raw {
    let [x, y, width, height] = *area;
    let area = Area {
        x,
        y,
        width,
        height,
    };
    let packing = [Packing::Levels, Packing::Paper, Packing::Scaled][usize::from(packing)];
    Page::new(target, area, gray, absolute, packing)
        .map_or(ptr::null_mut(), |page| Box::into_raw(page).cast())
}
#[cfg(feature = "app-test")]
#[no_mangle]
unsafe extern "C" fn xp_test_viewer_page_paint(page: Raw, target: &GlyphTarget, pass: u8) -> bool {
    let page = &*page.cast::<Page>();
    page.paint(target, pass);
    page.complete()
}
#[cfg(feature = "app-test")]
#[no_mangle]
unsafe extern "C" fn xp_test_viewer_page_generation(page: Raw, orientation: u8) -> u32 {
    (*page.cast::<Page>()).generation(orientation)
}
