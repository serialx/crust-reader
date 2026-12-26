#![forbid(unsafe_code)]
//! Streaming cover/thumbnail conversion with the existing integer box filter and Atkinson thresholds.
use super::alloc::vec::Vec;
use super::{zeros, Diagnostic, Error, Info, Read, Result, Rows};

/// Shared by screenshot, GIF, PNG and JPEG writers after dimensions are checked.
pub fn bmp_header(width: u32, height: i32, bits: u8, output: &mut [u8; 70]) -> usize {
    let colors = 1u32 << bits;
    let len = 54 + colors * 4;
    let size = (width * u32::from(bits)).div_ceil(32) * 4 * height.unsigned_abs();
    output.fill(0);
    output[..2].copy_from_slice(b"BM");
    for (offset, value) in [
        (2, len + size),
        (10, len),
        (14, 40),
        (18, width),
        (22, height as u32),
        (34, size),
        (38, 2835),
        (42, 2835),
        (46, colors),
        (50, colors),
    ] {
        output[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
    }
    output[26] = 1;
    output[28] = bits;
    for i in 0..colors as usize {
        output[54 + i * 4..57 + i * 4].fill((i as u32 * 255 / (colors - 1)) as u8);
    }
    len as usize
}

/// The source part and output size of a cropped or fitted picture. All sizes are 1..=3072.
#[derive(Debug, PartialEq, Eq)]
pub struct Layout {
    pub source_x: usize,
    pub source_y: usize,
    pub source_width: usize,
    pub source_height: usize,
    pub width: usize,
    pub height: usize,
}

pub fn layout(sw: usize, sh: usize, width: usize, height: usize, crop: bool) -> Layout {
    let mut out = Layout {
        source_x: 0,
        source_y: 0,
        source_width: sw,
        source_height: sh,
        width,
        height,
    };
    if crop {
        if sw * height > sh * width {
            out.source_width = (sh * width / height).max(1);
            out.source_x = (sw - out.source_width) / 2;
        } else {
            out.source_height = (sw * height / width).max(1);
            out.source_y = (sh - out.source_height) / 2;
        }
    } else if sw * height > sh * width {
        out.height = (sh * width / sw).max(1);
    } else {
        out.width = (sw * height / sh).max(1);
    }
    out
}

/// Pack one top-down BMP row with the converter's existing three Atkinson error rows.
pub fn pack_row(
    row: &mut [u8],
    errors: &mut [i16],
    error_row: &mut usize,
    width: usize,
    one_bit: bool,
    panel: Option<[u8; 4]>,
    pixel: impl Fn(usize) -> u8,
) {
    row.fill(0);
    pack_span(
        row,
        errors,
        *error_row,
        width,
        0..width,
        one_bit,
        panel,
        pixel,
    );
    finish_row(errors, error_row, width);
}

/// The error row just used becomes the empty row two lines down.
pub fn finish_row(errors: &mut [i16], error_row: &mut usize, width: usize) {
    let stride = width + 4;
    errors[*error_row * stride..][..stride].fill(0);
    *error_row = (*error_row + 1) % 3;
}

/// Add the pixels `span` to a cleared row, for sources that decode a row in parts.
/// The parts must come from left to right; `finish_row` ends the row.
#[inline(always)]
#[allow(clippy::too_many_arguments)]
pub fn pack_span(
    row: &mut [u8],
    errors: &mut [i16],
    error_row: usize,
    width: usize,
    span: core::ops::Range<usize>,
    one_bit: bool,
    panel: Option<[u8; 4]>,
    mut pixel: impl FnMut(usize) -> u8,
) {
    let stride = width + 4;
    let (a, rest) = errors.split_at_mut(stride);
    let (b, c) = rest.split_at_mut(stride);
    let c = &mut c[..stride];
    let (r0, r1, r2) = match error_row {
        0 => (a, b, c),
        1 => (b, c, a),
        _ => (c, a, b),
    };
    // One check here instead of one for each access below.
    assert!(span.end <= width && r0.len() == stride && r1.len() == stride && r2.len() == stride);
    for x in span {
        let gray = pixel(x);
        let adjusted = (i32::from(gray) + i32::from(r0[x + 2])).clamp(0, 255);
        let (quantized, level) = if one_bit {
            if adjusted < 128 {
                (0, 0)
            } else {
                (1, 255)
            }
        } else if let Some(levels) = panel {
            let mut i = 0;
            while i < 3 && adjusted * 2 >= i32::from(levels[i]) + i32::from(levels[i + 1]) {
                i += 1;
            }
            (i as u8, i32::from(levels[i]))
        } else if adjusted < 30 {
            (0, 15)
        } else if adjusted < 55 {
            (1, 35)
        } else if adjusted < 150 {
            (2, 90)
        } else {
            (3, 210)
        };
        let error = ((adjusted - level) >> 3) as i16;
        r0[x + 3] += error;
        r0[x + 4] += error;
        r1[x + 1] += error;
        r1[x + 2] += error;
        r1[x + 3] += error;
        r2[x + 2] += error;
        if one_bit {
            row[x / 8] |= quantized << (7 - x % 8);
        } else {
            row[x / 4] |= quantized << (6 - (x % 4) * 2);
        }
    }
}

#[test]
fn panel_thresholds_and_residuals() {
    for levels in [[0, 85, 170, 255], [0, 87, 168, 255]] {
        for gray in 0..=255u8 {
            let mut bytes = [0xff; 4];
            let mut errors = [0; 15];
            let mut index = 0;
            pack_row(
                &mut bytes,
                &mut errors,
                &mut index,
                1,
                false,
                Some(levels),
                |_| gray,
            );
            let level = levels
                .windows(2)
                .filter(|ab| 2 * i32::from(gray) >= i32::from(ab[0]) + i32::from(ab[1]))
                .count();
            assert_eq!(bytes, [(level as u8) << 6, 0, 0, 0]);
            assert_eq!(errors[7], (i16::from(gray) - i16::from(levels[level])) >> 3);
        }
    }
}

pub trait Write {
    fn write(&mut self, bytes: &[u8]) -> bool;
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct Config {
    pub width: i32,
    pub height: i32,
    pub one_bit: u8,
    pub crop: u8,
    pub original_thresholds: u8,
    pub levels: [u8; 4],
}

pub struct Bmp<'a> {
    output: &'a mut dyn Write,
    config: Config,
    source_x: usize,
    source_y: usize,
    source_width: usize,
    source_height: usize,
    canvas_height: usize,
    width: usize,
    height: usize,
    scale_x: u32,
    scale_y: u32,
    next_source_y: usize,
    out_y: usize,
    next_y_end: u32,
    gray: Vec<u8>,
    scaled: Vec<u8>,
    accum: Vec<u32>,
    packed: Vec<u8>,
    errors: Vec<i16>,
    error_row: usize,
}
impl<'a> Bmp<'a> {
    pub fn new(
        info: Info,
        config: Config,
        output: &'a mut dyn Write,
        input: &mut dyn Read,
    ) -> Result<Self> {
        let sw = info.width as usize;
        let sh = info.height as usize;
        if sw == 0
            || sh == 0
            || sw > 3072
            || sh > 3072
            || config.width <= 0
            || config.height <= 0
            || config.width > 3072
            || config.height > 3072
        {
            if sw == 0 || sh == 0 || sw > 3072 || sh > 3072 {
                input.diagnostic(Diagnostic::Dimensions, sw as u32, sh as u32, 0, 0);
            } else {
                input.diagnostic(
                    Diagnostic::OutputDimensions,
                    config.width as u32,
                    config.height as u32,
                    0,
                    0,
                );
            }
            return Err(Error::Format);
        }
        let Layout {
            source_x,
            source_y,
            source_width,
            source_height,
            width,
            height,
        } = layout(
            sw,
            sh,
            config.width as usize,
            config.height as usize,
            config.crop != 0,
        );
        let bits = if config.one_bit != 0 { 1 } else { 2 };
        let row_bytes = (width * bits).div_ceil(32) * 4;
        let colors = 1 << bits;
        let header_size = 54 + colors * 4;
        let image_size = row_bytes * height;
        if image_size + header_size > 4 * 1024 * 1024 {
            input.diagnostic(Diagnostic::OutputLimit, 0, 0, 0, 0);
            return Err(Error::Format);
        }
        let mut header = [0u8; 70];
        bmp_header(width as u32, -(height as i32), bits as u8, &mut header);
        if !output.write(&header[..header_size]) {
            input.diagnostic(Diagnostic::BmpHeader, 0, 0, 0, 0);
            return Err(Error::Output);
        }
        let scaling = source_width != width || source_height != height;
        Ok(Self {
            output,
            config,
            source_x,
            source_y,
            source_width,
            source_height,
            canvas_height: sh,
            width,
            height,
            scale_x: ((source_width << 16) / width) as u32,
            scale_y: ((source_height << 16) / height) as u32,
            next_source_y: 0,
            out_y: 0,
            next_y_end: ((source_height << 16) / height) as u32,
            gray: zeros(sw).inspect_err(|_| input.diagnostic(Diagnostic::BmpRows, 0, 0, 0, 0))?,
            scaled: zeros(if scaling { width } else { 0 })
                .inspect_err(|_| input.diagnostic(Diagnostic::Scaling, 0, 0, 0, 0))?,
            accum: zeros(if scaling { width * 2 } else { 0 })
                .inspect_err(|_| input.diagnostic(Diagnostic::Scaling, 0, 0, 0, 0))?,
            packed: zeros(row_bytes)
                .inspect_err(|_| input.diagnostic(Diagnostic::BmpRows, 0, 0, 0, 0))?,
            errors: zeros((width + 4) * 3).inspect_err(|_| {
                input.diagnostic(
                    if config.one_bit != 0 {
                        Diagnostic::Atkinson1
                    } else {
                        Diagnostic::Atkinson2
                    },
                    0,
                    0,
                    0,
                    0,
                )
            })?,
            error_row: 0,
        })
    }
    fn emit(&mut self, scaled: bool) -> bool {
        pack_row(
            &mut self.packed,
            &mut self.errors,
            &mut self.error_row,
            self.width,
            self.config.one_bit != 0,
            (self.config.original_thresholds != 0).then_some(self.config.levels),
            |x| {
                if scaled {
                    self.scaled[x]
                } else {
                    self.gray[self.source_x + x]
                }
            },
        );
        self.output.write(&self.packed)
    }
    fn canvas_row(&mut self, y: usize) -> bool {
        if y < self.source_y || y >= self.source_y + self.source_height {
            return true;
        }
        if self.scaled.is_empty() {
            return self.emit(false);
        }
        for x in 0..self.width {
            let begin = ((x as u32 * self.scale_x) >> 16) as usize;
            let end = (((x + 1) as u32 * self.scale_x) >> 16) as usize;
            let mut sum = 0;
            let mut count = 0;
            for sx in begin..end.min(self.source_width) {
                sum += self.gray[self.source_x + sx] as u32;
                count += 1;
            }
            if count == 0 && begin < self.source_width {
                sum = self.gray[self.source_x + begin] as u32;
                count = 1;
            }
            self.accum[x] += sum;
            self.accum[self.width + x] += count;
        }
        let end = ((y - self.source_y + 1) << 16) as u32;
        while end >= self.next_y_end && self.out_y < self.height {
            for x in 0..self.width {
                let count = self.accum[self.width + x];
                self.scaled[x] = self.accum[x].checked_div(count).unwrap_or(255) as u8;
            }
            if !self.emit(true) {
                return false;
            }
            self.out_y += 1;
            self.next_y_end = (self.out_y as u32 + 1) * self.scale_y;
            if end < self.next_y_end {
                self.accum.fill(0);
            }
        }
        true
    }
    fn gaps(&mut self, until: usize) -> bool {
        self.gray.fill(255);
        while self.next_source_y < until && self.next_source_y < self.canvas_height {
            if !self.canvas_row(self.next_source_y) {
                return false;
            }
            self.next_source_y += 1;
        }
        true
    }
    pub fn finish(&mut self) -> bool {
        self.gaps(self.canvas_height)
    }
}
impl Rows for Bmp<'_> {
    fn row(
        &mut self,
        info: Info,
        y: u16,
        pixels: &[u8],
        palette: &[u8],
        transparent: Option<u8>,
    ) -> bool {
        let y = info.y as usize + y as usize;
        if y >= self.canvas_height || !self.gaps(y) {
            return false;
        }
        for (dest, &index) in self.gray.iter_mut().skip(info.x as usize).zip(pixels) {
            if Some(index) != transparent {
                *dest = palette[index as usize];
            }
        }
        let result = self.canvas_row(y);
        self.next_source_y = y + 1;
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    struct Input;
    impl Read for Input {
        fn read(&mut self, _: u32, _: &mut [u8]) -> usize {
            0
        }
    }
    struct Output;
    impl Write for Output {
        fn write(&mut self, _: &[u8]) -> bool {
            true
        }
    }
    #[test]
    fn cropped_tall_and_wide_sources_stay_bounded() {
        for (width, height) in [(1, 3072), (3072, 1), (640, 480)] {
            for (target_w, target_h) in [(480, 800), (800, 480)] {
                let mut output = Output;
                let bmp = Bmp::new(
                    Info {
                        width,
                        height,
                        ..Info::default()
                    },
                    Config {
                        width: target_w,
                        height: target_h,
                        crop: 1,
                        one_bit: 0,
                        levels: [0, 85, 170, 255],
                        original_thresholds: 0,
                    },
                    &mut output,
                    &mut Input,
                )
                .unwrap();
                assert_eq!(
                    (bmp.width, bmp.height),
                    (target_w as usize, target_h as usize)
                );
                assert!(bmp.source_x + bmp.source_width <= width as usize);
                assert!(bmp.source_y + bmp.source_height <= height as usize);
            }
        }
    }
    #[test]
    fn fit_retains_the_whole_source() {
        let mut output = Output;
        let bmp = Bmp::new(
            Info {
                width: 640,
                height: 480,
                ..Info::default()
            },
            Config {
                width: 240,
                height: 400,
                crop: 0,
                one_bit: 0,
                levels: [0, 85, 170, 255],
                original_thresholds: 0,
            },
            &mut output,
            &mut Input,
        )
        .unwrap();
        assert_eq!((bmp.width, bmp.height), (240, 180));
        assert_eq!((bmp.source_width, bmp.source_height), (640, 480));
    }
    #[test]
    fn invalid_targets_are_rejected() {
        for (width, height) in [(0, 800), (480, -1), (480, 32767)] {
            let mut output = Output;
            assert!(Bmp::new(
                Info {
                    width: 1,
                    height: 1,
                    ..Info::default()
                },
                Config {
                    width,
                    height,
                    crop: 1,
                    one_bit: 0,
                    levels: [0, 85, 170, 255],
                    original_thresholds: 0
                },
                &mut output,
                &mut Input
            )
            .is_err());
        }
    }
}
