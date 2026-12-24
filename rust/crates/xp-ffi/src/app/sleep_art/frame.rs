use super::{bmp::Placed, Bitmap, Filter, Header, Paint, Reason, Refused, Scratch, Screen, Vec};
#[cfg(feature = "display-uc8253")]
use crate::image;
use crate::png;
use core::ops::Range;
#[cfg(feature = "display-uc8253")]
use core::{ffi::c_void, ptr};
#[cfg(feature = "display-uc8253")]
use xp_core::image::frame::Target;
use xp_core::image::Config;

/// All levels of the largest panel, 528 by 792 pixels of two bits.
const SPARSE_LIMIT: usize = 528 / 4 * 792;

/// A cover owns packed levels. An overlay owns sparse blocks with a separate
/// coverage bit so an explicitly white pixel can erase the previous page.
/// Over most of the panel that costs more than the panel itself, so there the
/// frame starts as a copy of the page and the overlay replaces its levels.
pub struct Frame {
    blocks: Vec<Vec<u8>>,
    x: i32,
    y: i32,
    width: i32,
    height: i32,
    lines: usize,
    stride: usize,
    pub(super) mask: usize,
    pub(super) page: bool,
    pub(super) failed: bool,
}

impl Frame {
    fn new(x: i32, y: i32, width: i32, height: i32, masked: bool) -> Paint<Self> {
        // C3 portrait and landscape, including the longer X4 edge.
        let short = width.min(height);
        let long = width.max(height);
        if short <= 0 || !((short <= 528 && long <= 792) || (short <= 480 && long <= 800)) {
            return Err(Refused);
        }
        let stride = (width as usize).div_ceil(4);
        let mask = if masked {
            (width as usize).div_ceil(8)
        } else {
            0
        };
        let lines = if masked { 16 } else { 8192 / stride };
        let count = (height as usize).div_ceil(lines);
        if !masked && count > 16 {
            return Err(Refused);
        }
        let mut blocks = Vec::new();
        blocks.try_reserve_exact(count).map_err(|_| Refused)?;
        blocks.resize_with(count, Vec::new);
        Ok(Self {
            blocks,
            x,
            y,
            width,
            height,
            lines,
            stride,
            mask,
            page: false,
            failed: false,
        })
    }

    pub fn overlay(screen: Screen) -> Paint<Self> {
        Self::new(0, 0, screen.width, screen.height, true)
    }

    /// All levels of the panel, white until `background` copies the page.
    pub fn page(screen: Screen, scratch: &mut impl Scratch) -> Paint<Self> {
        let mut frame = Self::new(0, 0, screen.width, screen.height, false)?;
        frame.page = true;
        frame.allocate(0..frame.height, scratch)?;
        for block in &mut frame.blocks {
            block.fill(255);
        }
        Ok(frame)
    }

    /// The panel source must add the page only below a sparse overlay.
    #[cfg(feature = "display-uc8253")]
    pub fn sparse(&self) -> bool {
        self.mask != 0
    }

    /// Copy the black pixels of physical rows from `first` on. The rows hold
    /// one bit per pixel, in the orientation of the panel target.
    #[cfg(feature = "display-uc8253")]
    pub fn background(
        &mut self,
        orientation: u8,
        first: i32,
        stride: usize,
        rows: &[u8],
        invert: bool,
    ) {
        let (width, height) = (self.width, self.height);
        for (row, bytes) in (first..).zip(rows.chunks_exact(stride)) {
            for (column, &byte) in (0..).step_by(8).zip(bytes) {
                let mut black = if invert { byte } else { !byte };
                while black != 0 {
                    let bit = black.leading_zeros();
                    black &= !(0x80 >> bit);
                    let px = column + bit as i32;
                    let (x, y) = match orientation {
                        0 => (width - 1 - row, px),
                        1 => (width - 1 - px, height - 1 - row),
                        2 => (row, height - 1 - px),
                        _ => (px, row),
                    };
                    if (0..width).contains(&x) && (0..height).contains(&y) {
                        self.set(x, y, 0);
                    }
                }
            }
        }
    }

    fn allocate(&mut self, window: Range<i32>, scratch: &mut impl Scratch) -> Paint {
        if window.start < 0 || window.end > self.height || window.start > window.end {
            return Err(Refused);
        }
        for index in window.start as usize / self.lines..(window.end as usize).div_ceil(self.lines)
        {
            let block = &mut self.blocks[index];
            if !block.is_empty() {
                continue;
            }
            let lines = if self.mask > 0 {
                self.lines
            } else {
                self.lines.min(self.height as usize - index * self.lines)
            };
            *block = super::zeroed(scratch, lines * (self.stride + self.mask))?;
        }
        Ok(())
    }

    /// One more sparse block would take more than the whole panel does.
    fn full(&self) -> bool {
        let used = self.blocks.iter().filter(|b| !b.is_empty()).count();
        (used + 1) * self.lines * (self.stride + self.mask) > SPARSE_LIMIT
    }

    fn row(&mut self, y: i32) -> &mut [u8] {
        let at = (y as usize % self.lines) * self.stride;
        &mut self.blocks[y as usize / self.lines][at..at + self.stride]
    }

    fn ensure(&mut self, y: i32, scratch: &mut impl Scratch) -> Paint {
        if self.failed || !(0..self.height).contains(&y) {
            return Err(Refused);
        }
        if self.blocks[y as usize / self.lines].is_empty()
            && (self.mask == 0 || self.full() || self.allocate(y..y + 1, scratch).is_err())
        {
            self.failed = true;
            return Err(Refused);
        }
        Ok(())
    }

    fn set(&mut self, x: i32, y: i32, level: u8) {
        let x = x as usize;
        let bits = &mut self.row(y)[x / 4];
        let shift = 6 - 2 * (x % 4);
        *bits = (*bits & !(3 << shift)) | (level << shift);
        if self.mask > 0 {
            let at = self.lines * self.stride + (y as usize % self.lines) * self.mask + x / 8;
            self.blocks[y as usize / self.lines][at] |= 0x80 >> (x % 8);
        }
    }

    pub fn pixel(&mut self, x: i32, y: i32, level: u8, scratch: &mut impl Scratch) {
        if (0..self.width).contains(&x) && self.ensure(y, scratch).is_ok() {
            self.set(x, y, level);
        }
    }

    pub fn regular(
        &mut self,
        screen: Screen,
        original: Header,
        source: &mut impl Bitmap,
        scratch: &mut impl Scratch,
    ) -> Paint {
        if !original.matches(source.header()) {
            return Err(Refused);
        }
        let place = Placed::new(screen, original)?;
        // Allocate sparse blocks only when a non-white sample survives clipping.
        place.read(source, None, false, scratch, |x, y, level, s| {
            self.pixel(x, y, level, s)
        })
    }

    pub fn plain<B: Bitmap>(
        screen: Screen,
        original: Header,
        scratch: &mut impl Scratch,
        reopen: impl FnOnce() -> Paint<B>,
    ) -> Paint<Self> {
        let place = Placed::new(screen, original)?;
        let mut frame = Self::new(place.x, place.y, place.width, place.height, false)?;
        frame.allocate(0..frame.height, scratch)?;
        let mut source = reopen()?;
        let h = source.header();
        h.validate()?;
        if !original.matches(h) {
            return Err(Refused);
        }
        if place.mapped(original) {
            for block in &mut frame.blocks {
                block.fill(255);
            }
            let white = original.gray && screen.filter == Filter::None;
            place.read(&mut source, None, white, scratch, |x, y, level, _| {
                frame.set(x - place.x, y - place.y, level)
            })?;
        } else {
            let mut file = super::zeroed(scratch, h.row_bytes)?;
            for i in 0..h.height {
                let y = if h.top_down { i } else { h.height - 1 - i };
                source.next(frame.row(y), &mut file)?;
            }
        }
        Ok(frame)
    }

    fn cover_rows(
        &mut self,
        source: &mut impl Bitmap,
        place: &Placed,
        window: Range<i32>,
        flatten: Option<bool>,
        scratch: &mut impl Scratch,
    ) -> Paint {
        if window.start == window.end {
            return Ok(());
        }
        self.allocate(window.clone(), scratch)?;
        let h = source.header();
        h.validate()?;
        if place.width != self.width || h.width != self.width || place.height != h.height {
            for y in window.clone() {
                self.row(y).fill(255);
            }
            place.read(
                source,
                Some(window.clone()),
                true,
                scratch,
                |x, y, level, s| self.pixel(x, y, level, s),
            )?;
        } else {
            let top = place.y;
            let bottom = top + h.height;
            for y in window.clone() {
                if !(top..bottom).contains(&y) {
                    self.row(y).fill(255);
                }
            }
            let first = window.start.max(top);
            let end = window.end.min(bottom);
            if first < end {
                source.seek_undithered(if h.top_down {
                    first - top
                } else {
                    bottom - end
                })?;
                let mut file = super::zeroed(scratch, h.row_bytes)?;
                for i in 0..end - first {
                    source.next(
                        self.row(if h.top_down { first + i } else { end - 1 - i }),
                        &mut file,
                    )?;
                }
            }
        }
        if let Some(invert) = flatten {
            for y in window {
                for byte in self.row(y) {
                    let white = (*byte >> 1) & *byte & 0x55;
                    *byte = (white * 3) ^ if invert { 255 } else { 0 };
                }
            }
        }
        Ok(())
    }

    /// Decode only the rows below the PNG while its inflate window is live.
    /// The reopened cover stays open across all three non-overlapping reads.
    pub fn cover<B: Bitmap, S: Scratch>(
        screen: Screen,
        original: Header,
        supported: bool,
        scratch: &mut S,
        reopen: impl FnOnce() -> Paint<B>,
        png: Option<&Png>,
        paint: impl FnOnce(&mut Self, &mut S) -> Paint,
    ) -> Paint<Self> {
        let place = Placed::new(screen, original)?;
        let mut frame = Self::new(0, 0, screen.width, screen.height, false)?;
        let mut source = reopen()?;
        if !original.matches(source.header()) {
            return Err(Refused);
        }
        let flatten = (!(original.gray && screen.original(supported)))
            .then_some(screen.filter == Filter::Inverted);
        let mut read = |frame: &mut Self, range, scratch: &mut S| {
            frame.cover_rows(&mut source, &place, range, flatten, scratch)
        };
        if let Some(png) = png {
            let first = png.config.y;
            let end = screen.height.min(
                first
                    + if png.config.exact != 0 {
                        screen.height
                    } else {
                        png.height
                    },
            );
            read(&mut frame, first..end, scratch)?;
            paint(&mut frame, scratch)?;
            read(&mut frame, 0..first, scratch)?;
            read(&mut frame, end..screen.height, scratch)?;
        } else {
            read(&mut frame, 0..screen.height, scratch)?;
            drop(source);
            paint(&mut frame, scratch)?;
        }
        Ok(frame)
    }

    /// # Safety
    /// The physical target lends valid, exclusive bytes for this band. It must
    /// not overlap the background or the packed source.
    #[cfg(feature = "display-uc8253")]
    pub unsafe fn paint(
        &self,
        mut t: Target,
        background: Option<&[u8]>,
        invert: bool,
        absolute: bool,
    ) -> Paint {
        if self.failed || t.data.is_null() {
            return Err(Refused);
        }
        t.absolute = u8::from(absolute && t.mode != 0);
        let relative = t.mode != 0 && !absolute;
        let dest = unsafe { core::slice::from_raw_parts_mut(t.data, t.len) };
        if let Some(src) = background.filter(|_| self.mask > 0 && !relative) {
            if src.len() != dest.len() {
                return Err(Refused);
            }
            for (d, s) in dest.iter_mut().zip(src) {
                *d = if invert { !*s } else { *s };
            }
        } else {
            dest.fill(if relative { 0 } else { 255 });
        }
        for (index, block) in self.blocks.iter().enumerate() {
            let first = index * self.lines;
            let count = self.lines.min(self.height as usize - first) as i32;
            if self.mask > 0 {
                if !block.is_empty() {
                    unsafe {
                        image::xp_sleep_overlay_rows(
                            &t,
                            first as i32,
                            self.width,
                            count,
                            block.as_ptr(),
                            block.as_ptr().add(self.lines * self.stride),
                        )
                    };
                }
            } else {
                if block.is_empty() {
                    return Err(Refused);
                }
                unsafe {
                    image::xp_viewer_packed_rows(
                        &t,
                        self.x,
                        self.y + first as i32,
                        self.width,
                        count,
                        block.as_ptr(),
                        0,
                    )
                };
            }
        }
        if self.mask == 0 && invert {
            for b in unsafe { core::slice::from_raw_parts_mut(t.data, t.len) } {
                *b = !*b;
            }
        }
        Ok(())
    }
}

pub struct Png {
    config: Config,
    height: i32,
}

impl Png {
    /// # Safety
    /// Read and context must remain valid until this dimensions probe returns.
    pub unsafe fn probe(screen: Screen, io: &png::Services) -> Paint<Self> {
        let (mut w, mut h) = (0, 0);
        if !unsafe { png::xp_png_dimensions(io.context, io.read, io.size, &mut w, &mut h) } {
            return Err(Refused);
        }
        Self::new(screen, w as i32, h as i32)
    }

    /// # Safety
    /// The caller opens a fresh PNG for each plane and lends the current
    /// framebuffer and progress callback for that pass only.
    pub unsafe fn buffered(&self, io: &png::Services) -> Paint {
        unsafe { png::xp_png_render(io, &self.config, false) }
            .then_some(())
            .ok_or(Refused)
    }

    /// True when sparse blocks with coverage need more memory than the panel.
    /// The picture is centered, and one that was scaled down fills the gap.
    pub fn dense(&self, screen: Screen) -> bool {
        let first = self.config.y.clamp(0, screen.height);
        let blocks = (screen.height - first + 15) / 16 - first / 16;
        let (width, height) = (screen.width as usize, screen.height as usize);
        blocks as usize * 16 * (width.div_ceil(4) + width.div_ceil(8)) > width.div_ceil(4) * height
    }

    pub fn new(screen: Screen, w: i32, h: i32) -> Paint<Self> {
        if !(1..=32767).contains(&w) || !(1..=32767).contains(&h) || w * h > 8388608 {
            return Err(Refused);
        }
        let p = screen.place(w, h);
        Ok(Self {
            height: h,
            config: Config {
                x: p.x,
                y: p.y,
                max_width: screen.width,
                max_height: screen.height,
                screen_width: screen.width,
                screen_height: screen.height,
                crop_x: p.crop_x,
                crop_y: p.crop_y,
                exact: u8::from(p.crop_x > 0.0 || p.crop_y > 0.0),
                dither: 0,
                alpha: 1,
                kind: 0,
            },
        })
    }

    /// # Safety
    /// The caller lends open PNG services through this decode, including the
    /// original progress/yield callback. Neither callback may reenter the frame.
    #[cfg(feature = "display-uc8253")]
    pub unsafe fn decode<S: Scratch>(
        &self,
        io: &png::Services,
        frame: &mut Frame,
        scratch: &mut S,
    ) -> Paint {
        struct Loan<'a, S> {
            frame: &'a mut Frame,
            scratch: &'a mut S,
        }
        unsafe extern "C" fn row<S: Scratch>(ctx: *mut c_void, y: i32) -> *mut u8 {
            let loan = unsafe { &mut *ctx.cast::<Loan<S>>() };
            if loan.frame.ensure(y, loan.scratch).is_err() {
                return ptr::null_mut();
            }
            loan.frame.row(y).as_mut_ptr()
        }
        unsafe extern "C" fn mask<S: Scratch>(ctx: *mut c_void, y: i32) -> *mut u8 {
            let loan = unsafe { &mut *ctx.cast::<Loan<S>>() };
            let f = &mut *loan.frame;
            let at = f.lines * f.stride + (y as usize % f.lines) * f.mask;
            unsafe { f.blocks[y as usize / f.lines].as_mut_ptr().add(at) }
        }
        scratch.because(Reason::Unreadable);
        if (frame.width, frame.height) != (self.config.screen_width, self.config.screen_height) {
            return Err(Refused);
        }
        let coverage = (frame.mask != 0).then_some(mask::<S> as unsafe extern "C" fn(_, _) -> _);
        let mut loan = Loan { frame, scratch };
        let drawn = unsafe {
            png::overlay::xp_png_overlay(
                io,
                &self.config,
                ptr::from_mut(&mut loan).cast(),
                Some(row::<S>),
                coverage,
            )
        };
        match drawn {
            png::Fault::None => return Ok(()),
            png::Fault::Data => {}
            png::Fault::Memory => scratch.because(Reason::Memory),
        }
        Err(Refused)
    }
}
