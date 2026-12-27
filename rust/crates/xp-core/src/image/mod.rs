#![allow(unsafe_code)]
//! Integer image processing; codecs and storage handles remain with the caller.
extern crate alloc;
use alloc::vec::Vec;
#[cfg(feature = "s3-images")]
pub(crate) mod accelerated;
pub mod bmp;
pub mod cache;
pub mod frame;
pub mod overlay;
pub mod probe;
pub mod span;
use cache::{ByteSink, PixelCacheWriter};
use frame::{Target, Writer};

#[repr(u32)]
#[derive(Clone, Copy)]
pub enum Diagnostic {
    CacheBand = 256,
    CacheAllocation = 257,
    CacheOpen = 258,
    CacheHeader = 259,
    CacheStarted = 260,
    CacheRow = 261,
    CacheClose = 262,
    CacheWritten = 263,
    OutputDimensions = 264,
    RowAllocation = 265,
    Configuration = 266,
    PngSummary = 267,
    JpegSummary = 268,
}

fn dimensions(width: i32, height: i32) -> u32 {
    u32::from(width as u16) | (u32::from(height as u16) << 16)
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct Config {
    pub x: i32,
    pub y: i32,
    pub max_width: i32,
    pub max_height: i32,
    pub screen_width: i32,
    pub screen_height: i32,
    pub crop_x: f32,
    pub crop_y: f32,
    pub exact: u8,
    pub dither: u8,
    pub alpha: u8,
    pub kind: u8,
}
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Plan {
    pub width: i32,
    pub height: i32,
    pub denominator: i32,
    pub max_rows: i32,
}
#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Png,
    Jpeg,
    Gif,
}

pub struct PackedRow<'a> {
    pub levels: &'a mut [u8],
    pub coverage: Option<&'a mut [u8]>,
}

/// # Safety
/// Each target lends exclusive writable memory until the next target call or the
/// enclosing pipeline call returns. ByteSink operations must preserve that loan.
pub unsafe trait Sink: ByteSink {
    /// The returned target remains exclusively writable until the next target callback; IO preserves it.
    fn target(&mut self) -> Target;
    /// A packed destination already contains the background. Visible PNG pixels replace its two-bit samples.
    fn packed_row(&mut self, _y: i32) -> Option<PackedRow<'_>> {
        None
    }
}

pub struct Row<'a> {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
    pub stride: i32,
    pub pixels: &'a [u8],
    pub palette: &'a [u8],
    pub pixel_type: u8,
    pub depth: u8,
    pub has_alpha: bool,
    pub transparent: u32,
}

pub struct Pipeline {
    config: Config,
    kind: Kind,
    pub plan: Plan,
    src_width: i32,
    src_height: i32,
    crop_left: i32,
    crop_top: i32,
    visible_width: i32,
    visible_height: i32,
    fine_x: i32,
    fine_y: i32,
    inv_x: i32,
    inv_y: i32,
    last_y: i32,
    next_y: i32,
    line: Vec<u8>,
    #[cfg(not(feature = "s3-images"))]
    extra: Vec<u8>,
    #[cfg(feature = "s3-images")]
    levels: accelerated::Levels,
    cache: PixelCacheWriter,
    failed: bool,
}

impl Pipeline {
    pub fn new(
        config: Config,
        width: i32,
        height: i32,
        progressive: bool,
        sink: &mut impl ByteSink,
    ) -> Option<Self> {
        if width <= 0
            || height <= 0
            || width > 32767
            || height > 32767
            || width as i64 * height as i64 > 8388608
            || !config.crop_x.is_finite()
            || !config.crop_y.is_finite()
        {
            sink.image_diagnostic(Diagnostic::Configuration, 0, 0, 0, 0);
            return None;
        }
        let kind = match config.kind {
            0 => Kind::Png,
            1 => Kind::Jpeg,
            2 => Kind::Gif,
            _ => {
                sink.image_diagnostic(Diagnostic::Configuration, 0, 0, 0, 0);
                return None;
            }
        };
        let crop_x = if kind == Kind::Gif {
            0.0
        } else {
            config.crop_x.clamp(0.0, 0.99)
        };
        let crop_y = if kind == Kind::Gif {
            0.0
        } else {
            config.crop_y.clamp(0.0, 0.99)
        };
        let mut crop_left = (width as f32 * crop_x / 2.0) as i32;
        let mut crop_top = (height as f32 * crop_y / 2.0) as i32;
        let mut visible_width = width - 2 * crop_left;
        let mut visible_height = height - 2 * crop_top;
        let (dw, dh, scale) = if config.exact != 0 && config.max_width > 0 && config.max_height > 0
        {
            (
                config.max_width,
                config.max_height,
                config.max_width as f32 / visible_width as f32,
            )
        } else {
            let sx = if kind == Kind::Jpeg
                && (config.max_width <= 0 || visible_width <= config.max_width)
            {
                1.0
            } else {
                config.max_width as f32 / visible_width as f32
            };
            let sy = if kind == Kind::Jpeg
                && (config.max_height <= 0 || visible_height <= config.max_height)
            {
                1.0
            } else {
                config.max_height as f32 / visible_height as f32
            };
            let scale = (if sx < sy { sx } else { sy }).min(1.0);
            (
                (visible_width as f32 * scale) as i32,
                (visible_height as f32 * scale) as i32,
                scale,
            )
        };
        if kind == Kind::Png && (-32768..=32767).contains(&dw) && (-32768..=32767).contains(&dh) {
            sink.image_diagnostic(
                Diagnostic::PngSummary,
                dimensions(width, height),
                dimensions(visible_width, visible_height),
                dimensions(dw, dh),
                scale.to_bits(),
            );
        }
        if dw <= 0 || dh <= 0 {
            sink.image_diagnostic(
                Diagnostic::OutputDimensions,
                u32::from(config.kind),
                dw as u32,
                dh as u32,
                0,
            );
            return None;
        }
        if dw > 32767
            || dh > 32767
            || config.x < 0
            || config.y < 0
            || config.x > 32767
            || config.y > 32767
        {
            sink.image_diagnostic(Diagnostic::Configuration, 0, 0, 0, 0);
            return None;
        }
        let denominator = if kind != Kind::Jpeg {
            1
        } else if progressive || scale <= 0.125 {
            8
        } else if scale <= 0.25 {
            4
        } else if scale <= 0.5 {
            2
        } else {
            1
        };
        if kind == Kind::Jpeg {
            let sw = (width + denominator - 1) / denominator;
            let sh = (height + denominator - 1) / denominator;
            crop_left = (sw as f32 * crop_x / 2.0) as i32;
            crop_top = (sh as f32 * crop_y / 2.0) as i32;
            visible_width = sw - 2 * crop_left;
            visible_height = sh - 2 * crop_top;
            let source = width as u32
                | ((height as u32) << 15)
                | ((denominator as u32).trailing_zeros() << 30);
            let output = dimensions(dw, dh) | (u32::from(progressive) << 31);
            sink.image_diagnostic(
                Diagnostic::JpegSummary,
                source,
                output,
                scale.to_bits(),
                (dw as f32 / visible_width as f32).to_bits(),
            );
        }
        let fine_x = (dw as i64 * 65536 / visible_width as i64) as i32;
        let fine_y = (dh as i64 * 65536 / visible_height as i64) as i32;
        Some(Self {
            config,
            kind,
            plan: Plan {
                width: dw,
                height: dh,
                denominator,
                max_rows: if kind == Kind::Jpeg {
                    ((16i64 * fine_y as i64) >> 16) as i32 + 2
                } else {
                    1
                },
            },
            src_width: width,
            src_height: height,
            crop_left,
            crop_top,
            visible_width,
            visible_height,
            fine_x,
            fine_y,
            inv_x: (visible_width as i64 * 65536 / dw as i64) as i32,
            inv_y: (visible_height as i64 * 65536 / dh as i64) as i32,
            last_y: -1,
            next_y: 0,
            line: Vec::new(),
            #[cfg(not(feature = "s3-images"))]
            extra: Vec::new(),
            #[cfg(feature = "s3-images")]
            levels: accelerated::Levels::default(),
            cache: PixelCacheWriter::default(),
            failed: false,
        })
    }
    pub fn prepare(&mut self, sink: &mut impl ByteSink) -> bool {
        let bytes = match self.kind {
            Kind::Png => self.src_width as usize * if self.config.alpha != 0 { 2 } else { 1 },
            Kind::Gif => self.src_width as usize,
            Kind::Jpeg => return true,
        };
        if self.line.try_reserve_exact(bytes).is_err() {
            sink.image_diagnostic(
                Diagnostic::RowAllocation,
                u32::from(self.config.kind),
                bytes as u32,
                0,
                0,
            );
            return false;
        }
        self.line.resize(bytes, 0);
        #[cfg(not(feature = "s3-images"))]
        if self.kind == Kind::Gif {
            if self.extra.try_reserve_exact(bytes).is_err() {
                sink.image_diagnostic(
                    Diagnostic::RowAllocation,
                    u32::from(self.config.kind),
                    bytes as u32,
                    0,
                    0,
                );
                return false;
            }
            self.extra.resize(bytes, 255);
        }
        true
    }
    pub fn start_cache(&mut self, sink: &mut impl Sink) -> bool {
        self.cache
            .begin(sink, self.plan.width, self.plan.height, self.plan.max_rows)
    }
    pub fn abort(&mut self, sink: &mut impl Sink) {
        self.cache.abort(sink);
    }
    pub fn finish(&mut self, sink: &mut impl Sink) -> bool {
        if self.kind == Kind::Gif {
            self.gaps(self.src_height, sink);
        }
        #[cfg(feature = "s3-images")]
        if self.levels.pending() {
            let width = self
                .plan
                .width
                .min(self.config.screen_width - self.config.x);
            // SAFETY: Borrow the final target for this flush only.
            let writer = unsafe { Writer::new(sink.target()) };
            self.levels.flush(&writer, self.config.x, width);
        }
        if self.failed {
            self.cache.abort(sink);
            return false;
        }
        if self.cache.active {
            self.cache.finish(sink)
        } else {
            self.cache.abort(sink);
            false
        }
    }
    pub fn success(&self) -> bool {
        !self.failed
    }
    pub fn row(&mut self, row: Row<'_>, sink: &mut impl Sink) -> bool {
        if self.failed {
            return false;
        }
        let ok = match self.kind {
            Kind::Png => self.png(row, sink),
            Kind::Jpeg => self.jpeg(row, sink),
            Kind::Gif => self.gif(row, sink),
        };
        if !ok {
            self.failed = true;
        }
        ok
    }
    fn range(&self, y: i32) -> (i32, i32) {
        let first = y * self.plan.height / self.visible_height;
        let end = if self.plan.height > self.visible_height {
            (y + 1) * self.plan.height / self.visible_height
        } else {
            first + 1
        };
        (first.max(self.last_y + 1), end.min(self.plan.height))
    }
    fn render_line(&mut self, first: i32, end: i32, sink: &mut impl Sink) {
        if first >= end || first >= self.plan.height {
            return;
        }
        // SAFETY: Sink contract lends exclusive access until the next target callback; IO preserves it.
        let mut writer = unsafe { Writer::new(sink.target()) };
        for y in first..end {
            self.last_y = y;
            let out_y = self.config.y + y;
            if out_y >= self.config.screen_height {
                continue;
            }
            writer.begin_row(out_y);
            if self.cache.active && !self.cache.advance(sink, y) && self.kind == Kind::Gif {
                self.failed = true;
                return;
            }
            let mut packed = sink.packed_row(out_y);
            let line = self.line.as_slice();
            let preserve_alpha = self.kind == Kind::Png && self.config.alpha != 0;
            let mut sx = self.crop_left;
            let mut error = 0;
            let width = self
                .plan
                .width
                .min(self.config.screen_width - self.config.x)
                .max(0);
            if packed.is_none() && !preserve_alpha && writer.inert() {
                // Cache-only rows: the loop below would store only these cache levels.
                self.cache_line(y, out_y, width);
                continue;
            }
            #[cfg(feature = "s3-images")]
            if self.config.dither != 0 && !preserve_alpha && packed.is_none() {
                if let Some(row) = self.levels.row(&writer, self.config.x, out_y, width) {
                    for gray in row.iter_mut() {
                        *gray = line[sx as usize];
                        error += self.visible_width;
                        while error >= self.plan.width {
                            error -= self.plan.width;
                            sx += 1;
                        }
                    }
                    accelerated::dither(row, self.config.x, out_y);
                    if self.cache.active {
                        for (x, &level) in row.iter().enumerate() {
                            self.cache.pixel(x as i32, y, level);
                        }
                    }
                    continue;
                }
            }
            for x in 0..width {
                let out_x = self.config.x + x;
                let visible = if preserve_alpha {
                    let alpha = line[self.src_width as usize + sx as usize];
                    alpha >= 8
                        && alpha > frame::BAYER[((out_y & 3) * 4 + (out_x & 3)) as usize] * 16
                } else {
                    true
                };
                if visible {
                    let gray = line[sx as usize];
                    let value = if self.config.dither != 0 {
                        frame::dither(gray, out_x, out_y)
                    } else if self.kind == Kind::Png {
                        gray >> 6
                    } else {
                        gray / 85
                    };
                    if let Some(row) = packed.as_mut() {
                        if out_x >= 0 {
                            if let Some(byte) = row.levels.get_mut(out_x as usize / 4) {
                                let shift = 6 - (out_x as usize % 4) * 2;
                                *byte = (*byte & !(3 << shift)) | (value << shift);
                                if let Some(mask) = row.coverage.as_mut() {
                                    mask[out_x as usize / 8] |= 0x80 >> (out_x as usize % 8);
                                }
                            }
                        }
                    } else {
                        writer.pixel(out_x, value, preserve_alpha);
                    }
                    if self.cache.active {
                        self.cache.pixel(x, y, value);
                    }
                }
                error += self.visible_width;
                while error >= self.plan.width {
                    error -= self.plan.width;
                    sx += 1;
                }
            }
        }
    }
    fn png(&mut self, row: Row<'_>, sink: &mut impl Sink) -> bool {
        if row.y < self.crop_top || row.y >= self.crop_top + self.visible_height {
            return true;
        }
        let (first, end) = self.range(row.y - self.crop_top);
        if first >= end || first >= self.plan.height {
            return true;
        }
        let width = self.src_width as usize;
        let retain = self.config.alpha != 0;
        if self.line.len() < width * (if retain { 2 } else { 1 })
            || ![1, 2, 4, 8].contains(&row.depth)
        {
            return false;
        }
        if row.pixel_type == 0 && row.depth == 8 && !row.has_alpha && !retain {
            let Some(pixels) = row.pixels.get(..width) else {
                return false;
            };
            self.line[..width].copy_from_slice(pixels);
            self.render_line(first, end, sink);
            return true;
        }
        // 8-bit RGB and RGBA rows without retained alpha: the generic loop below, over whole pixels.
        if row.depth == 8 && !retain && matches!(row.pixel_type, 2 | 6) {
            let channels = if row.pixel_type == 2 { 3 } else { 4 };
            if let Some(pixels) = row.pixels.get(..width * channels) {
                let transparent = row.has_alpha.then_some(row.transparent);
                color_to_gray(&mut self.line[..width], pixels, transparent);
                self.render_line(first, end, sink);
                return true;
            }
        }
        for x in 0..width {
            let sample = |x: usize| -> Option<u8> {
                if row.depth == 8 {
                    return row.pixels.get(x).copied();
                }
                let bit = x * row.depth as usize;
                row.pixels.get(bit / 8).map(|b| {
                    (b >> (8 - row.depth - (bit & 7) as u8)) & ((1u16 << row.depth) - 1) as u8
                })
            };
            let rgb = |p: &[u8]| -> u8 {
                ((p[0] as u32 * 77 + p[1] as u32 * 150 + p[2] as u32 * 29) >> 8) as u8
            };
            let expand = |s: u8| -> u8 {
                if row.depth == 8 {
                    s
                } else {
                    (s as u32 * 255 / ((1u32 << row.depth) - 1)) as u8
                }
            };
            let (gray, alpha) = match row.pixel_type {
                0 => {
                    let Some(s) = sample(x) else {
                        return false;
                    };
                    (
                        expand(s),
                        if row.has_alpha && s == row.transparent as u8 {
                            0
                        } else {
                            255
                        },
                    )
                }
                2 => {
                    let Some(p) = row.pixels.get(x * 3..x * 3 + 3) else {
                        return false;
                    };
                    let color = (p[0] as u32) << 16 | (p[1] as u32) << 8 | p[2] as u32;
                    (
                        rgb(p),
                        if row.has_alpha && color == row.transparent {
                            0
                        } else {
                            255
                        },
                    )
                }
                3 => {
                    let Some(s) = sample(x) else {
                        return false;
                    };
                    if row.palette.is_empty() {
                        (expand(s), 255)
                    } else {
                        let i = s as usize;
                        let Some(p) = row.palette.get(i * 3..i * 3 + 3) else {
                            return false;
                        };
                        let alpha = if row.has_alpha {
                            let Some(&a) = row.palette.get(768 + i) else {
                                return false;
                            };
                            a
                        } else {
                            255
                        };
                        (rgb(p), alpha)
                    }
                }
                4 => {
                    let Some(p) = row.pixels.get(x * 2..x * 2 + 2) else {
                        return false;
                    };
                    (p[0], p[1])
                }
                6 => {
                    let Some(p) = row.pixels.get(x * 4..x * 4 + 4) else {
                        return false;
                    };
                    (rgb(p), p[3])
                }
                _ => (128, 255),
            };
            self.line[x] = if retain || alpha == 255 {
                gray
            } else {
                ((gray as u32 * alpha as u32 + 255 * (255 - alpha as u32)) / 255) as u8
            };
            if retain {
                self.line[width + x] = alpha;
            }
        }
        self.render_line(first, end, sink);
        true
    }
    fn gaps(&mut self, until: i32, sink: &mut impl Sink) {
        while !self.failed && self.next_y < until && self.next_y < self.src_height {
            #[cfg(not(feature = "s3-images"))]
            self.line.copy_from_slice(&self.extra);
            #[cfg(feature = "s3-images")]
            self.line.fill(255);
            let (first, end) = self.range(self.next_y);
            self.render_line(first, end, sink);
            self.next_y += 1;
        }
    }
    fn gif(&mut self, row: Row<'_>, sink: &mut impl Sink) -> bool {
        if row.y < 0
            || row.y >= self.src_height
            || row.width < 0
            || row.pixels.len() < row.width as usize
            || self.line.len() != self.src_width as usize
        {
            return false;
        }
        self.gaps(row.y, sink);
        if self.failed {
            return false;
        }
        if row.has_alpha || row.x != 0 || row.width != self.src_width {
            #[cfg(not(feature = "s3-images"))]
            self.line.copy_from_slice(&self.extra);
            #[cfg(feature = "s3-images")]
            self.line.fill(255);
        }
        let first = row.x.max(0);
        let end = (row.x + row.width).min(self.src_width);
        if first < end {
            let Some(palette) = row.palette.first_chunk::<256>() else {
                return false;
            };
            let pixels = &row.pixels[(first - row.x) as usize..(end - row.x) as usize];
            let output = &mut self.line[first as usize..end as usize];
            if row.has_alpha {
                for (&index, gray) in pixels.iter().zip(output) {
                    if index != row.transparent as u8 {
                        *gray = palette[index as usize];
                    }
                }
            } else {
                for (&index, gray) in pixels.iter().zip(output) {
                    *gray = palette[index as usize];
                }
            }
        }
        let (first, end) = self.range(row.y);
        self.render_line(first, end, sink);
        self.next_y = row.y + 1;
        !self.failed
    }
    fn jpeg(&mut self, row: Row<'_>, sink: &mut impl Sink) -> bool {
        if row.stride <= 0 || row.width <= 0 || row.height <= 0 {
            return true;
        }
        if row.width > row.stride || row.pixels.len() < (row.stride as usize * row.height as usize)
        {
            return false;
        }
        let bx = row.x - self.crop_left;
        let by = row.y - self.crop_top;
        let x_end = bx + row.width;
        let y_end = by + row.height;
        let mut y0 = ((by as i64 * self.fine_y as i64) >> 16) as i32;
        let mut y1 = if y_end >= self.visible_height {
            self.plan.height
        } else {
            ((y_end as i64 * self.fine_y as i64) >> 16) as i32
        };
        let mut x0 = ((bx as i64 * self.fine_x as i64) >> 16) as i32;
        let mut x1 = if x_end >= self.visible_width {
            self.plan.width
        } else {
            ((x_end as i64 * self.fine_x as i64) >> 16) as i32
        };
        y0 = y0.max(-self.config.y);
        y1 = y1.min(
            self.plan
                .height
                .min(self.config.screen_height - self.config.y),
        );
        x0 = x0.max(-self.config.x);
        x1 = x1.min(
            self.plan
                .width
                .min(self.config.screen_width - self.config.x),
        );
        if y0 >= y1 || x0 >= x1 {
            return true;
        }
        // SAFETY: Sink contract lends the active renderer target.
        let mut writer = unsafe { Writer::new(sink.target()) };
        if self.cache.active {
            self.cache.advance(sink, y0);
        }
        let exact = self.fine_x == 65536 && self.fine_y == 65536;
        let bilinear = self.fine_x > 65536 && self.fine_y > 65536;
        if writer.inert() {
            if let Some(ok) = self.jpeg_cache(&row, (bx, by), (x0, x1), (y0, y1), exact, bilinear) {
                return ok;
            }
        }
        for y in y0..y1 {
            let oy = self.config.y + y;
            writer.begin_row(oy);
            #[cfg(feature = "s3-images")]
            let mut levels = if self.config.dither != 0 {
                self.levels.row(&writer, self.config.x + x0, oy, x1 - x0)
            } else {
                None
            };
            let sy = y.wrapping_mul(self.inv_y);
            let ly = if exact {
                y - by
            } else {
                ((sy >> 16) - by).clamp(0, row.height - 1)
            };
            let ly1 = (((sy >> 16) - by) + 1).clamp(0, row.height - 1);
            let fy = sy & 65535;
            for x in x0..x1 {
                let ox = self.config.x + x;
                let sx = x.wrapping_mul(self.inv_x);
                let lx = if exact {
                    x - bx
                } else {
                    ((sx >> 16) - bx).clamp(0, row.width - 1)
                };
                let gray = if bilinear {
                    let lx1 = (((sx >> 16) - bx) + 1).clamp(0, row.width - 1);
                    let fx = sx & 65535;
                    let top = (row.pixels[(ly * row.stride + lx) as usize] as i32 * (65536 - fx)
                        + row.pixels[(ly * row.stride + lx1) as usize] as i32 * fx)
                        >> 16;
                    let bot = (row.pixels[(ly1 * row.stride + lx) as usize] as i32 * (65536 - fx)
                        + row.pixels[(ly1 * row.stride + lx1) as usize] as i32 * fx)
                        >> 16;
                    ((top * (65536 - fy) + bot * fy) >> 16) as u8
                } else {
                    let Some(&gray) = row.pixels.get((ly * row.stride + lx) as usize) else {
                        return false;
                    };
                    gray
                };
                #[cfg(feature = "s3-images")]
                if let Some(line) = levels.as_mut() {
                    line[(x - x0) as usize] = gray;
                    continue;
                }
                let value = if self.config.dither != 0 {
                    frame::dither(gray, ox, oy)
                } else {
                    gray / 85
                };
                writer.pixel(ox, value, false);
                if self.cache.active {
                    self.cache.pixel(x, y, value);
                }
            }
            #[cfg(feature = "s3-images")]
            if let Some(line) = levels {
                accelerated::dither(line, self.config.x + x0, oy);
                if self.cache.active {
                    for (i, &level) in line.iter().enumerate() {
                        self.cache.pixel(x0 + i as i32, y, level);
                    }
                }
            }
        }
        #[cfg(feature = "s3-images")]
        self.levels.flush(&writer, self.config.x + x0, x1 - x0);
        true
    }

    /// The cache levels of one `render_line` row, packed; one copy for every sink type.
    #[inline(never)]
    #[optimize(speed)]
    fn cache_line(&mut self, y: i32, out_y: i32, width: i32) {
        if !self.cache.active {
            return;
        }
        let Some(out) = self.cache.row_mut(y) else {
            return;
        };
        let line = self.line.as_slice();
        let deltas = dither_deltas(out_y, self.config.x);
        let (dither, png) = (self.config.dither != 0, self.kind == Kind::Png);
        let (visible_width, plan_width) = (self.visible_width, self.plan.width);
        let (mut sx, mut error) = (self.crop_left, 0);
        cache::pack_row(
            out,
            0,
            width,
            #[inline(always)]
            |lane| {
                let gray = line[sx as usize];
                error += visible_width;
                while error >= plan_width {
                    error -= plan_width;
                    sx += 1;
                }
                if png && !dither {
                    gray >> 6
                } else {
                    quantize(gray, deltas[lane], dither)
                }
            },
        );
    }

    /// Cache-only JPEG block: the scalar loop's levels a packed row at a time. None leaves
    /// blocks whose unclamped exact indexes the scalar loop must reject to that loop.
    fn jpeg_cache(
        &mut self,
        row: &Row<'_>,
        (bx, by): (i32, i32),
        (x0, x1): (i32, i32),
        (y0, y1): (i32, i32),
        exact: bool,
        bilinear: bool,
    ) -> Option<bool> {
        if exact && (y0 < by || y1 - by > row.height || x0 < bx || x1 - bx > row.width) {
            return None;
        }
        if !self.cache.active {
            return Some(true);
        }
        let (stride, last_x, inv_x) = (row.stride, row.width - 1, self.inv_x);
        let dither = self.config.dither != 0;
        for y in y0..y1 {
            let oy = self.config.y + y;
            let Some(out) = self.cache.row_mut(y) else {
                continue;
            };
            // 1:1 means inv = 65536, so once the guard passed the clamps below change nothing.
            let sy = y.wrapping_mul(self.inv_y);
            let ly = ((sy >> 16) - by).clamp(0, row.height - 1);
            let ly1 = (((sy >> 16) - by) + 1).clamp(0, row.height - 1);
            let fy = sy & 65535;
            let top_line = &row.pixels[(ly * stride) as usize..];
            let bottom_line = &row.pixels[(ly1 * stride) as usize..];
            let deltas = dither_deltas(oy, self.config.x);
            let mut sx = x0.wrapping_mul(inv_x);
            let level = |gray: u8, lane: usize| quantize(gray, deltas[lane], dither);
            // Upscaling is rare: only the scaling closure is forced inline.
            if bilinear {
                cache::pack_row(
                    out,
                    x0,
                    x1,
                    #[inline(never)]
                    |lane| {
                        let left = ((sx >> 16) - bx).clamp(0, last_x) as usize;
                        let right = (((sx >> 16) - bx) + 1).clamp(0, last_x) as usize;
                        let fx = sx & 65535;
                        let top = (top_line[left] as i32 * (65536 - fx)
                            + top_line[right] as i32 * fx)
                            >> 16;
                        let bot = (bottom_line[left] as i32 * (65536 - fx)
                            + bottom_line[right] as i32 * fx)
                            >> 16;
                        sx = sx.wrapping_add(inv_x);
                        level(((top * (65536 - fy) + bot * fy) >> 16) as u8, lane)
                    },
                );
            } else {
                cache::pack_row(
                    out,
                    x0,
                    x1,
                    #[inline(always)]
                    |lane| {
                        let gray = top_line[((sx >> 16) - bx).clamp(0, last_x) as usize];
                        sx = sx.wrapping_add(inv_x);
                        level(gray, lane)
                    },
                );
            }
        }
        Some(true)
    }
}

/// 8-bit RGB (`pixels` 3 bytes a pixel) or RGBA rows to gray with the generic PNG loop's
/// formulas: RGB equal to `transparent` is white, RGBA blends over white.
#[inline(never)]
fn color_to_gray(line: &mut [u8], pixels: &[u8], transparent: Option<u32>) {
    let luma = |p: &[u8]| ((p[0] as u32 * 77 + p[1] as u32 * 150 + p[2] as u32 * 29) >> 8) as u8;
    if pixels.len() == line.len() * 3 {
        #[cfg(feature = "s3-images")]
        if transparent.is_none() {
            return accelerated::rgb(pixels, line);
        }
        for (gray, p) in line.iter_mut().zip(pixels.as_chunks::<3>().0) {
            let color = (p[0] as u32) << 16 | (p[1] as u32) << 8 | p[2] as u32;
            *gray = if transparent == Some(color) {
                255
            } else {
                luma(p)
            };
        }
    } else {
        for (gray, p) in line.iter_mut().zip(pixels.as_chunks::<4>().0) {
            let (value, alpha) = (luma(p) as u32, p[3] as u32);
            *gray = if alpha == 255 {
                value as u8
            } else {
                ((value * alpha + 255 * (255 - alpha)) / 255) as u8
            };
        }
    }
}

/// `frame::dither` with a row offset from `dither_deltas`, or the plain JPEG/GIF levels.
#[inline(always)]
#[optimize(speed)]
fn quantize(gray: u8, delta: i32, dither: bool) -> u8 {
    if dither {
        ((gray as i32 + delta).clamp(0, 255) >> 6) as u8
    } else {
        gray / 85
    }
}

/// `frame::dither` offsets for one output row, indexed by cache column & 3.
#[inline(always)]
fn dither_deltas(out_y: i32, x: i32) -> [i32; 4] {
    let row = ((out_y & 3) * 4) as usize;
    core::array::from_fn(|lane| {
        (frame::BAYER[row + ((x + lane as i32) & 3) as usize] as i32 - 8) * 5
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec;

    struct Recorder {
        bytes: Vec<u8>,
        live: Option<Vec<u8>>,
    }
    impl ByteSink for Recorder {
        fn open(&mut self) -> bool {
            true
        }
        fn write(&mut self, bytes: &[u8]) -> bool {
            self.bytes.extend_from_slice(bytes);
            true
        }
        fn close(&mut self) -> bool {
            true
        }
        fn abort(&mut self) {
            self.bytes.clear();
        }
    }
    // SAFETY: the live buffer outlives every writer built from it.
    unsafe impl Sink for Recorder {
        fn target(&mut self) -> Target {
            let (data, len, rows) = match self.live.as_mut() {
                Some(buffer) => (buffer.as_mut_ptr(), buffer.len(), 8),
                None => (core::ptr::NonNull::<u8>::dangling().as_ptr(), 0, 0),
            };
            Target {
                data,
                len,
                stride: 100,
                origin: 0,
                rows,
                width: 800,
                height: 480,
                mode: 0,
                orientation: 0,
                absolute: 0,
            }
        }
    }

    struct Rng(u32);
    impl Rng {
        fn next(&mut self) -> u32 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 17;
            self.0 ^= self.0 << 5;
            self.0
        }
    }

    fn config(kind: u8, x: i32, y: i32, max: (i32, i32), exact: u8, dither: u8) -> Config {
        Config {
            x,
            y,
            max_width: max.0,
            max_height: max.1,
            screen_width: 480,
            screen_height: 800,
            crop_x: 0.0,
            crop_y: 0.0,
            exact,
            dither,
            alpha: 0,
            kind,
        }
    }

    // Cache bytes and row results of one decode, through the row kernel or the scalar loop.
    fn jpeg(
        config: Config,
        size: (i32, i32),
        block: (i32, i32),
        seed: u32,
        live: bool,
    ) -> (Vec<u8>, Vec<bool>) {
        let mut sink = Recorder {
            bytes: Vec::new(),
            live: live.then(|| vec![0xff; 100 * 8]),
        };
        let mut pipeline = Pipeline::new(config, size.0, size.1, false, &mut sink).unwrap();
        let d = pipeline.plan.denominator;
        let (w, h) = ((size.0 + d - 1) / d, (size.1 + d - 1) / d);
        let mut results = Vec::new();
        if !pipeline.start_cache(&mut sink) {
            return (sink.bytes, results);
        }
        let mut rng = Rng(seed);
        for by in (0..h).step_by(block.1 as usize) {
            for bx in (0..w).step_by(block.0 as usize) {
                let stride = block.0;
                let pixels: Vec<u8> = (0..stride * block.1).map(|_| rng.next() as u8).collect();
                results.push(pipeline.row(
                    Row {
                        x: bx,
                        y: by,
                        width: block.0.min(w - bx),
                        height: block.1.min(h - by),
                        stride,
                        pixels: &pixels,
                        palette: &[],
                        pixel_type: 0,
                        depth: 8,
                        has_alpha: false,
                        transparent: 0,
                    },
                    &mut sink,
                ));
            }
        }
        results.push(pipeline.finish(&mut sink));
        (sink.bytes, results)
    }

    #[test]
    fn jpeg_cache_rows_match_the_scalar_loop() {
        let mut cases = 0;
        for (size, max, exact) in [
            ((1200, 1600), (512, 682), 1),
            ((600, 800), (512, 682), 1),
            ((600, 800), (300, 400), 1),
            ((97, 61), (400, 300), 1),
            ((160, 96), (160, 96), 1),
            ((333, 517), (200, 700), 0),
            ((64, 64), (480, 800), 0),
            ((1000, 60), (480, 40), 1),
        ] {
            for (x, y) in [(0, 0), (8, 14), (3, 5), (1, 2)] {
                for dither in [0, 1] {
                    for block in [(16, 16), (8, 8), (48, 16), (13, 7)] {
                        let c = config(1, x, y, max, exact, dither);
                        let seed = 1 + cases;
                        let fast = jpeg(c, size, block, seed, false);
                        let scalar = jpeg(c, size, block, seed, true);
                        assert!(
                            !fast.0.is_empty(),
                            "{size:?} {max:?} {x},{y} {dither} {block:?}"
                        );
                        assert!(
                            fast == scalar,
                            "{size:?} {max:?} {x},{y} {dither} {block:?}"
                        );
                        cases += 1;
                    }
                }
            }
        }
    }

    fn bitmap(
        kind: u8,
        config: Config,
        size: (i32, i32),
        pixel_type: u8,
        seed: u32,
        live: bool,
    ) -> Vec<u8> {
        let mut sink = Recorder {
            bytes: Vec::new(),
            live: live.then(|| vec![0xff; 100 * 8]),
        };
        let mut pipeline = Pipeline::new(config, size.0, size.1, false, &mut sink).unwrap();
        assert!(pipeline.prepare(&mut sink) && pipeline.start_cache(&mut sink));
        let mut rng = Rng(seed);
        let channels = if pixel_type == 2 { 3 } else { 1 };
        let palette: Vec<u8> = (0..256).map(|_| rng.next() as u8).collect();
        for y in 0..size.1 {
            if kind == 2 && y % 3 == 1 {
                continue;
            }
            let pixels: Vec<u8> = (0..size.0 * channels).map(|_| rng.next() as u8).collect();
            assert!(pipeline.row(
                Row {
                    x: 0,
                    y,
                    width: size.0,
                    height: 1,
                    stride: size.0,
                    pixels: &pixels,
                    palette: &palette,
                    pixel_type,
                    depth: 8,
                    has_alpha: false,
                    transparent: 0,
                },
                &mut sink,
            ));
        }
        assert!(pipeline.finish(&mut sink));
        sink.bytes
    }

    #[test]
    fn png_and_gif_cache_rows_match_the_scalar_loop() {
        let mut seed = 7;
        for (size, max, exact) in [
            ((600, 800), (512, 682), 1),
            ((97, 61), (400, 300), 1),
            ((333, 517), (200, 700), 0),
            ((40, 900), (480, 800), 0),
        ] {
            for (x, y) in [(0, 0), (8, 14), (3, 5)] {
                for dither in [0, 1] {
                    for (kind, pixel_type) in [(0, 0), (0, 2), (2, 0)] {
                        let c = config(kind, x, y, max, exact, dither);
                        seed += 1;
                        let fast = bitmap(kind, c, size, pixel_type, seed, false);
                        let scalar = bitmap(kind, c, size, pixel_type, seed, true);
                        assert!(!fast.is_empty());
                        assert!(fast == scalar, "{kind} {size:?} {max:?} {x},{y} {dither}");
                    }
                }
            }
        }
    }

    fn color_row(y: i32, w: i32, pixels: &[u8], pixel_type: u8, has_alpha: bool) -> Row<'_> {
        Row {
            x: 0,
            y,
            width: w,
            height: 1,
            stride: w,
            pixels,
            palette: &[],
            pixel_type,
            depth: 8,
            has_alpha,
            transparent: 0x010203,
        }
    }

    // RGB and RGBA rows give the .px2 of gray rows made with the generic loop's formulas.
    #[test]
    fn color_rows_match_their_gray_conversion() {
        let mut rng = Rng(5);
        for (pixel_type, has_alpha) in [(2u8, false), (2, true), (6, false)] {
            let c = config(0, 8, 14, (512, 682), 1, 1);
            let (w, h) = (97, 61);
            let mut color = Recorder {
                bytes: Vec::new(),
                live: None,
            };
            let mut gray = Recorder {
                bytes: Vec::new(),
                live: None,
            };
            let mut a = Pipeline::new(c, w, h, false, &mut color).unwrap();
            let mut b = Pipeline::new(c, w, h, false, &mut gray).unwrap();
            assert!(a.prepare(&mut color) && a.start_cache(&mut color));
            assert!(b.prepare(&mut gray) && b.start_cache(&mut gray));
            let channels = if pixel_type == 2 { 3 } else { 4 };
            for y in 0..h {
                let mut pixels: Vec<u8> = (0..w * channels).map(|_| rng.next() as u8).collect();
                if has_alpha {
                    pixels[..3].copy_from_slice(&[1, 2, 3]);
                }
                let levels: Vec<u8> = pixels
                    .chunks(channels as usize)
                    .map(|p| {
                        let luma =
                            ((p[0] as u32 * 77 + p[1] as u32 * 150 + p[2] as u32 * 29) >> 8) as u8;
                        let alpha = if channels == 4 {
                            p[3]
                        } else if has_alpha && p[..3] == [1, 2, 3] {
                            0
                        } else {
                            255
                        };
                        if alpha == 255 {
                            luma
                        } else {
                            ((luma as u32 * alpha as u32 + 255 * (255 - alpha as u32)) / 255) as u8
                        }
                    })
                    .collect();
                assert!(a.row(color_row(y, w, &pixels, pixel_type, has_alpha), &mut color));
                assert!(b.row(color_row(y, w, &levels, 0, false), &mut gray));
            }
            assert!(a.finish(&mut color) && b.finish(&mut gray));
            assert!(color.bytes == gray.bytes, "{pixel_type} {has_alpha}");
        }
    }

    #[test]
    fn pack_row_matches_pixel_writes() {
        let mut rng = Rng(99);
        for _ in 0..2000 {
            let len = 1 + rng.next() as usize % 9;
            let x0 = (rng.next() % 48) as i32 - 6;
            let x1 = x0 + (rng.next() % 48) as i32;
            let fill = rng.next() as u8;
            let levels: Vec<u8> = (0..64).map(|_| (rng.next() & 3) as u8).collect();
            let mut expected = vec![fill; len];
            for x in x0..x1 {
                if x >= 0 && (x as usize / 4) < len {
                    let shift = 6 - (x & 3) * 2;
                    let byte = &mut expected[x as usize / 4];
                    *byte = (*byte & !(3 << shift)) | (levels[(x - x0) as usize] << shift);
                }
            }
            let mut actual = vec![fill; len];
            let mut next = 0;
            cache::pack_row(&mut actual, x0, x1, |lane| {
                assert_eq!(lane as i32, (x0 + next as i32) & 3);
                next += 1;
                levels[next - 1]
            });
            assert_eq!(actual, expected, "{len} {x0} {x1}");
        }
    }
}
