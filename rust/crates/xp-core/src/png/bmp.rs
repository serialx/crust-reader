#![forbid(unsafe_code)]
//! PNG cover scaling and Atkinson output, preserving the existing BMP bytes.
use super::alloc::vec::Vec;
use super::{zeros, Decoder, Diagnostic, Info, Source};
use crate::image::Row;

#[repr(C)]
#[derive(Clone, Copy)]
pub struct Config {
    pub width: i32,
    pub height: i32,
    pub one_bit: bool,
    pub crop: bool,
    pub original_thresholds: bool,
    pub levels: [u8; 4],
}

pub trait Output {
    fn write(&mut self, bytes: &[u8]) -> bool;
    fn yield_rows(&mut self);
    fn diagnostic(&mut self, _event: Diagnostic, _a: u32, _b: u32, _c: u32, _d: u32) {}
}

struct Bmp {
    width: usize,
    height: u32,
    scale_x: u32,
    scale_y: u32,
    scaling: bool,
    y: u32,
    next_y: u32,
    row: Vec<u8>,
    gray: Vec<u8>,
    errors: Vec<i16>,
    accum: Vec<u32>,
    counts: Vec<u32>,
    error_row: usize,
    config: Config,
}

impl Bmp {
    fn new(info: Info, config: Config, output: &mut impl Output) -> Option<Self> {
        let mut width = info.width;
        let mut height = info.height;
        let scaling = config.width > 0
            && config.height > 0
            && (width as i32 != config.width || height as i32 != config.height);
        let (scale_x, scale_y) = if scaling {
            let sx = config.width as f32 / info.width as f32;
            let sy = config.height as f32 / info.height as f32;
            let scale = if config.crop { sx.max(sy) } else { sx.min(sy) };
            width = ((info.width as f32 * scale) as u32).max(1);
            height = ((info.height as f32 * scale) as u32).max(1);
            ((info.width << 16) / width, (info.height << 16) / height)
        } else {
            (65536, 65536)
        };
        // The BMP header stores signed dimensions; reject unrepresentable output.
        if width > i32::MAX as u32 || height > i32::MAX as u32 || scale_x == 0 || scale_y == 0 {
            return None;
        }
        if scaling {
            output.diagnostic(Diagnostic::Scaling, info.width, info.height, width, height);
        }
        let width = width as usize;
        let stride = (width * if config.one_bit { 1 } else { 2 }).div_ceil(32) * 4;
        Some(Self {
            width,
            height,
            scale_x,
            scale_y,
            scaling,
            y: 0,
            next_y: scale_y,
            row: zeros(stride).or_else(|| {
                output.diagnostic(Diagnostic::RowScratch, stride as u32, 0, 0, 0);
                None
            })?,
            gray: zeros(info.width as usize).or_else(|| {
                output.diagnostic(Diagnostic::RowScratch, info.width, 0, 0, 0);
                None
            })?,
            errors: zeros(width.checked_add(4)?.checked_mul(3)?).or_else(|| {
                output.diagnostic(
                    if config.one_bit {
                        Diagnostic::Atkinson1
                    } else {
                        Diagnostic::Atkinson2
                    },
                    0,
                    0,
                    0,
                    0,
                );
                None
            })?,
            accum: zeros(if scaling { width } else { 0 }).or_else(|| {
                output.diagnostic(Diagnostic::Accumulators, 0, 0, 0, 0);
                None
            })?,
            counts: zeros(if scaling { width } else { 0 }).or_else(|| {
                output.diagnostic(Diagnostic::Accumulators, 0, 0, 0, 0);
                None
            })?,
            error_row: 0,
            config,
        })
    }

    fn header(&self, output: &mut impl Output) -> bool {
        if (self.row.len() as u64 * u64::from(self.height)) > u64::from(u32::MAX - 70) {
            return false;
        }
        let mut header = [0; 70];
        let size = xp_gif::bmp::bmp_header(
            self.width as u32,
            -(self.height as i32),
            if self.config.one_bit { 1 } else { 2 },
            &mut header,
        );
        output.write(&header[..size])
    }

    fn emit(&mut self, output: &mut impl Output) -> bool {
        xp_gif::bmp::pack_row(
            &mut self.row,
            &mut self.errors,
            &mut self.error_row,
            self.width,
            self.config.one_bit,
            self.config
                .original_thresholds
                .then_some(self.config.levels),
            |x| {
                if self.scaling {
                    self.accum[x].checked_div(self.counts[x]).unwrap_or(0) as u8
                } else {
                    self.gray[x]
                }
            },
        );
        self.y += 1;
        let ok = output.write(&self.row);
        if self.y.is_multiple_of(8) {
            output.yield_rows();
        }
        ok
    }

    fn row(&mut self, row: Row<'_>, entries: usize, output: &mut impl Output) -> bool {
        let depth = row.depth as usize;
        let rgb = |p: &[u8], step: usize| -> u8 {
            #[cfg(feature = "s3-images")]
            {
                ((p[0] as u32 * 77 + p[step] as u32 * 150 + p[step * 2] as u32 * 29) >> 8) as u8
            }
            #[cfg(not(feature = "s3-images"))]
            {
                ((p[0] as u32 * 25 + p[step] as u32 * 50 + p[step * 2] as u32 * 25) / 100) as u8
            }
        };
        #[cfg(feature = "s3-images")]
        let vector = row.pixel_type == 2 && depth == 8;
        #[cfg(not(feature = "s3-images"))]
        let vector = false;
        #[cfg(feature = "s3-images")]
        if vector {
            crate::image::accelerated::rgb(row.pixels, &mut self.gray);
        }
        if !vector {
            for (x, gray) in self.gray.iter_mut().enumerate() {
                let pixel = match row.pixel_type {
                    0 => {
                        if depth >= 8 {
                            row.pixels[x * (depth / 8)]
                        } else {
                            let mask = (1 << depth) - 1;
                            (((row.pixels[x * depth / 8] as usize
                                >> (8 - depth - (x * depth % 8)))
                                & mask)
                                * 255
                                / mask) as u8
                        }
                    }
                    2 | 6 => {
                        let step = depth / 8;
                        let channels = if row.pixel_type == 2 { 3 } else { 4 };
                        rgb(&row.pixels[x * channels * step..], step)
                    }
                    3 => {
                        let mask = (1 << depth) - 1;
                        let mut index = (row.pixels[x * depth / 8] as usize
                            >> (8 - depth - x * depth % 8))
                            & mask;
                        if index >= entries {
                            index = 0;
                        }
                        rgb(&row.palette[index * 3..], 1)
                    }
                    4 => row.pixels[x * 2 * (depth / 8)],
                    _ => return false,
                };
                *gray = pixel;
            }
        }
        if !self.scaling {
            return self.emit(output);
        }
        for x in 0..self.width {
            let start = (x as u32 * self.scale_x) >> 16;
            let end = ((x + 1) as u32 * self.scale_x) >> 16;
            let mut sum = 0;
            let mut count = 0;
            for sx in start..end.min(self.gray.len() as u32) {
                sum += self.gray[sx as usize] as u32;
                count += 1;
            }
            if count == 0 && start < self.gray.len() as u32 {
                sum = self.gray[start as usize] as u32;
                count = 1;
            }
            self.accum[x] += sum;
            self.counts[x] += count;
        }
        let source_y = (row.y as u32 + 1) << 16;
        while source_y >= self.next_y && self.y < self.height {
            if !self.emit(output) {
                return false;
            }
            self.next_y = (self.y + 1) * self.scale_y;
            if source_y >= self.next_y {
                continue;
            }
            self.accum.fill(0);
            self.counts.fill(0);
        }
        true
    }
}

pub fn convert(
    decoder: &mut Decoder,
    source: &mut impl Source,
    config: Config,
    output: &mut impl Output,
) -> bool {
    if !decoder.chunk(source) {
        source.diagnostic(Diagnostic::Idat, 0, 0, 0, 0);
        return false;
    }
    let Some(mut bmp) = Bmp::new(decoder.info, config, output) else {
        return false;
    };
    if !bmp.header(output) {
        return false;
    }
    let ok = decoder.decode(source, |row, entries| bmp.row(row, entries, output));
    if ok {
        output.diagnostic(Diagnostic::Complete, 0, 0, 0, 0);
    }
    ok
}
