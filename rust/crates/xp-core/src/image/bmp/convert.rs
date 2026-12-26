#![forbid(unsafe_code)]
//! Scale a BMP for the portrait display the way book covers are converted: crop
//! or fit, then one Atkinson pass into a two-bit BMP. One-bit sources stay one-bit,
//! so black and white pictures keep their refresh path.
use super::{zeros, Dither, File, Log, Reader, Vec, CHUNK};
use crate::gif::bmp::{bmp_header, layout};

pub trait Output {
    fn write(&mut self, bytes: &[u8]) -> bool;
    /// Called now and then, so other tasks can run.
    fn pause(&mut self);
}

#[derive(Clone, Copy)]
pub struct Target {
    pub width: u32,
    pub height: u32,
    pub crop: bool,
    /// The gray levels of the panel, or the older thresholds.
    pub panel: Option<[u8; 4]>,
}

/// Source position of output index `i` in 8.8 fixed point, pixel centers aligned.
fn position(i: usize, output: usize, source: usize) -> usize {
    ((2 * i + 1) * source).saturating_sub(output) * 128 / output
}

/// The last two brightness rows that were read.
struct Rows<'a, F> {
    reader: &'a mut Reader,
    file: &'a mut F,
    raw: Vec<u8>,
    gray: Vec<u8>,
    loaded: [Option<usize>; 2],
    top: usize,
}

impl<F: File> Rows<'_, F> {
    /// The place of row `y`. The row `keep` stays available.
    fn load(&mut self, y: usize, keep: Option<usize>) -> Option<usize> {
        if let Some(slot) = self.loaded.iter().position(|&row| row == Some(y)) {
            return Some(slot);
        }
        let slot = usize::from(keep.is_some() && self.loaded[0] == keep);
        let width = self.reader.width as usize;
        let gray = &mut self.gray[slot * width..][..width];
        if self
            .reader
            .gray_row(self.file, (self.top + y) as i32, gray, &mut self.raw)
            .is_err()
        {
            self.file.log(Log::SourceRow, y as u32);
            return None;
        }
        self.loaded[slot] = Some(y);
        Some(slot)
    }

    fn row(&self, slot: usize) -> &[u8] {
        let width = self.reader.width as usize;
        &self.gray[slot * width..][..width]
    }
}

/// One output row between two source rows; `wy` is the weight of the second.
#[inline(never)]
#[optimize(speed)]
fn blend(sums: &mut [u32], first: &[u8], second: &[u8], wy: u32) {
    let (width, source) = (sums.len(), first.len().min(second.len()));
    let (first, second) = (&first[..source], &second[..source]);
    for (x, sum) in sums.iter_mut().enumerate() {
        let at = position(x, width, source);
        let x0 = (at >> 8).min(source - 1);
        let x1 = (x0 + 1).min(source - 1);
        let wx = at as u32 & 0xff;
        let across = |row: &[u8]| u32::from(row[x0]) * (256 - wx) + u32::from(row[x1]) * wx;
        *sum = (across(first) * (256 - wy) + across(second) * wy) >> 16;
    }
}

/// Add the average of each source box of one row.
#[inline(never)]
#[optimize(speed)]
fn gather(sums: &mut [u32], source: &[u8]) {
    let width = sums.len();
    let mut x0 = 0;
    for (x, sum) in sums.iter_mut().enumerate() {
        let end = (x + 1) * source.len() / width;
        let x1 = end.max(x0 + 1);
        let total: u32 = source[x0..x1].iter().map(|&gray| u32::from(gray)).sum();
        *sum += total / (x1 - x0) as u32;
        x0 = end;
    }
}

/// False leaves an incomplete output.
#[inline(never)]
pub fn convert(file: &mut impl File, output: &mut impl Output, target: Target) -> bool {
    let mut reader = Reader::new(false, None);
    if let Err(error) = reader.parse(file) {
        file.log(Log::Source, error as u32);
        return false;
    }
    if !reader.complete(file)
        || !(1..=3072).contains(&target.width)
        || !(1..=3072).contains(&target.height)
    {
        return false;
    }
    let place = layout(
        reader.width as usize,
        reader.height as usize,
        target.width as usize,
        target.height as usize,
        target.crop,
    );
    let (source_width, source_height) = (place.source_width, place.source_height);
    let (width, height) = (place.width, place.height);
    let enlarge = width > source_width;
    let one_bit = reader.one_bit();
    let direct = reader.native && (source_width, source_height) == (width, height);
    let top_down = reader.top_down;
    let bits = if one_bit { 1 } else { 2 };
    let row_bytes = (width * bits).div_ceil(32) * 4;

    let raw_bytes = reader.file_bytes();
    let gray_bytes = reader.width as usize * 2;
    let raw = zeros(raw_bytes);
    let gray = zeros(gray_bytes);
    let sums = zeros::<u32>(width);
    let packed = zeros(row_bytes);
    let (Some(raw), Some(gray), Some(mut sums), Some(mut packed)) = (raw, gray, sums, packed)
    else {
        let bytes = raw_bytes + gray_bytes + width * 4 + row_bytes;
        file.log(Log::ConvertBuffers, bytes as u32);
        return false;
    };
    let mut dither = Vec::new();
    if !direct {
        let Some(rows) = Dither::new(width) else {
            file.log(Log::ConvertDitherer, width as u32);
            return false;
        };
        dither = rows;
    }

    // Emit rows in source file order so card reads stay sequential.
    let mut header = [0; 70];
    let signed = if top_down {
        -(height as i32)
    } else {
        height as i32
    };
    let header_bytes = bmp_header(width as u32, signed, bits as u8, &mut header);
    if !output.write(&header[..header_bytes]) {
        file.log(Log::ConvertHeader, 0);
        return false;
    }
    let mut rows = Rows {
        reader: &mut reader,
        file,
        raw,
        gray,
        loaded: [None; 2],
        top: place.source_y,
    };
    for i in 0..height {
        let y = if top_down { i } else { height - 1 - i };
        if enlarge {
            let at = position(y, height, source_height);
            let y0 = (at >> 8).min(source_height - 1);
            let y1 = (y0 + 1).min(source_height - 1);
            let wy = if y0 < y1 { at as u32 & 0xff } else { 0 };
            let Some(first) = rows.load(y0, Some(y1)) else {
                return false;
            };
            let Some(second) = rows.load(y1, Some(y0)) else {
                return false;
            };
            let first = &rows.row(first)[place.source_x..][..source_width];
            let second = &rows.row(second)[place.source_x..][..source_width];
            blend(&mut sums, first, second, wy);
        } else {
            // Area average over the source box covered by this output row.
            let y0 = y * source_height / height;
            let y1 = (y0 + 1).max((y + 1) * source_height / height);
            sums.fill(0);
            for k in y0..y1 {
                let Some(slot) = rows.load(if top_down { k } else { y0 + y1 - 1 - k }, None) else {
                    return false;
                };
                let source = &rows.row(slot)[place.source_x..][..source_width];
                gather(&mut sums, source);
            }
            for sum in &mut sums {
                *sum /= (y1 - y0) as u32;
            }
        }

        packed.fill(0);
        for (part, sums) in sums.chunks(CHUNK).enumerate() {
            let mut gray = [0; CHUNK];
            for (gray, &sum) in gray.iter_mut().zip(sums) {
                *gray = sum as u8;
            }
            let (first, gray) = (part * CHUNK, &gray[..sums.len()]);
            if let Some(dither) = dither.first_mut() {
                dither.span(&mut packed, width, first, gray, one_bit, target.panel);
            } else {
                for (x, &gray) in (first..).zip(gray) {
                    let level = gray >> (8 - bits);
                    packed[x * bits / 8] |= level << (8 - bits - x * bits % 8);
                }
            }
        }
        if let Some(dither) = dither.first_mut() {
            dither.finish(width);
        }
        if !output.write(&packed) {
            rows.file.log(Log::ConvertWrite, 0);
            return false;
        }
        if i % 64 == 63 {
            output.pause();
        }
    }
    true
}
