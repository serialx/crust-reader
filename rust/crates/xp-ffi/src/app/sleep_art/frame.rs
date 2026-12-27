#![allow(unsafe_code)]
use super::{bmp::Placed, Bitmap, Filter, Header, Paint, Reason, Refused, Scratch, Screen, Vec};
#[cfg(feature = "display-uc8253")]
use crate::image;
use crate::png;
#[cfg(feature = "display-uc8253")]
#[path = "compact.rs"]
mod compact;
use core::ops::Range;
#[cfg(feature = "display-uc8253")]
use core::{ffi::c_void, ptr};
#[cfg(feature = "display-uc8253")]
use xp_core::image::frame::Target;
use xp_core::image::Config;

/// Rows of one cell. A sparse block has two cells of levels, and its coverage
/// takes the room of a third one.
const CELL: usize = 8;
/// The X4 in landscape. Only the tests have a panel with fewer rows.
const SHORTEST: usize = 480;
/// This cell takes its place from the coverage, after the first page pass.
const LATE: u8 = 0x80;

/// A cover owns packed levels. An overlay owns sparse blocks with a separate
/// coverage bit so an explicitly white pixel can erase the previous page.
/// Over most of the panel that costs more than the panel itself. There the
/// frame holds the page too, and the overlay replaces its levels. It starts
/// that way, or `settle` turns the sparse blocks into it.
pub struct Frame {
    blocks: Vec<Vec<u8>>,
    /// Place of each cell in the blocks of a settled overlay, else empty.
    cells: Vec<u8>,
    /// First file row that is not drawn yet.
    next: i32,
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
            cells: Vec::new(),
            next: 0,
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

    /// Keep the drawn part of an overlay that needs more blocks than the panel
    /// is worth, and make room for the page around it. The page must then come
    /// twice: below the drawn blocks, and in the place of their coverage.
    #[inline(never)]
    pub fn settle(&mut self, scratch: &mut impl Scratch) -> bool {
        if self.mask == 0 || !self.cells.is_empty() || !self.full() {
            return false;
        }
        let (count, used) = ((self.height as usize).div_ceil(CELL), self.used());
        let more = count.saturating_sub(3 * used);
        let Ok(mut cells) = super::zeroed(scratch, count) else {
            return false;
        };
        let Ok(rest) = super::zeroed(scratch, more * CELL * self.stride) else {
            return false;
        };
        // A drawn block keeps its cells. The others take what is free: the
        // coverage, the end of a block below the panel, and the new cells.
        let mut place = 0;
        for (index, _) in (0..).zip(&self.blocks).filter(|(_, b)| !b.is_empty()) {
            for cell in cells.iter_mut().skip(2 * index).take(2) {
                *cell = place + 1;
                place += 1;
            }
            place = place.next_multiple_of(3);
        }
        let mut free = 0;
        for index in 0..count {
            if cells[index] == 0 {
                while cells.contains(&(free + 1)) {
                    free += 1;
                }
                cells[index] = LATE | (free + 1);
                free += 1;
            }
        }
        for cell in &mut cells {
            *cell -= 1;
        }
        self.blocks.retain(|b| !b.is_empty());
        if more > 0 {
            self.blocks.push(rest);
        }
        self.blocks.shrink_to_fit();
        // The page has only black pixels to add.
        for block in &mut self.blocks[..used] {
            let (levels, coverage) = block.split_at_mut(self.lines * self.stride);
            for (row, covered) in levels
                .chunks_exact_mut(self.stride)
                .zip(coverage.chunks_exact(self.mask))
            {
                for (x, level) in row.iter_mut().enumerate() {
                    let open = !(covered[x / 2] << (4 * (x % 2))) >> 4;
                    let pairs = (open | open << 2) & 0x33;
                    *level |= ((pairs | pairs << 1) & 0x55) * 3;
                }
            }
        }
        self.cells = cells;
        self.page = true;
        self.failed = false;
        true
    }

    /// After the page came once: true if it must come again.
    pub fn page_again(&mut self) -> bool {
        if self.mask == 0 {
            return false;
        }
        self.mask = 0;
        for index in 0..self.cells.len() {
            if self.cells[index] & LATE != 0 {
                let (block, at) = self.locate(index * CELL);
                self.blocks[block][at..at + CELL * self.stride].fill(255);
            }
        }
        true
    }

    /// The page may write here in this pass.
    #[cfg(feature = "display-uc8253")]
    fn open(&self, x: usize, y: usize) -> bool {
        let Some(cell) = self.cells.get(y / CELL) else {
            return true;
        };
        if self.mask == 0 || cell & LATE != 0 {
            return self.mask == 0 && cell & LATE != 0;
        }
        let block = &self.blocks[self.locate(y).0];
        let at = self.lines * self.stride + y % self.lines * self.mask + x / 8;
        block[at] & (0x80 >> (x % 8)) == 0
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
                    if (0..width).contains(&x)
                        && (0..height).contains(&y)
                        && self.open(x as usize, y as usize)
                    {
                        self.row(y)[x as usize / 4] &= !(0xc0 >> (2 * (x % 4)));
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

    fn used(&self) -> usize {
        self.blocks.iter().filter(|b| !b.is_empty()).count()
    }

    /// One more sparse block would take more than the whole panel does.
    fn full(&self) -> bool {
        (self.used() + 1) * 3 * CELL > (self.height as usize).max(SHORTEST)
    }

    /// The block of a row, and where the row starts in it.
    #[inline(always)]
    fn locate(&self, y: usize) -> (usize, usize) {
        match self.cells.get(y / CELL) {
            None => (y / self.lines, y % self.lines * self.stride),
            Some(&cell) => {
                let cell = usize::from(cell & !LATE);
                (cell / 3, (cell % 3 * CELL + y % CELL) * self.stride)
            }
        }
    }

    fn row(&mut self, y: i32) -> &mut [u8] {
        let (block, at) = self.locate(y as usize);
        &mut self.blocks[block][at..at + self.stride]
    }

    fn ensure(&mut self, y: i32, scratch: &mut impl Scratch) -> Paint {
        if self.failed || !(0..self.height).contains(&y) {
            return Err(Refused);
        }
        if self.cells.is_empty()
            && self.blocks[y as usize / self.lines].is_empty()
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

    /// A pixel outside the panel is no error. After an error none is drawn.
    pub fn pixel(&mut self, x: i32, y: i32, level: u8, scratch: &mut impl Scratch) -> Paint {
        if (0..self.width).contains(&x) && self.ensure(y, scratch).is_ok() {
            self.set(x, y, level);
        }
        if self.failed {
            Err(Refused)
        } else {
            Ok(())
        }
    }

    /// Draw from the first missing file row on. A frame that settles in between
    /// keeps the rows before it.
    pub fn alpha<F: super::Input>(
        &mut self,
        screen: Screen,
        source: &mut super::bmp::Alpha<'_, F>,
        scratch: &mut impl Scratch,
    ) -> Paint {
        source.resume(scratch)?;
        let mut next = self.next;
        let drawn = source.read(screen, &mut next, |x, y, level| {
            self.pixel(x, y, level, scratch)
        });
        self.next = next;
        drawn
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
        let mut next = self.next;
        let drawn = place.read(source, None, &mut next, false, scratch, |x, y, level, s| {
            self.pixel(x, y, level, s)
        });
        self.next = next;
        drawn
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
            place.read(
                &mut source,
                None,
                &mut 0,
                white,
                scratch,
                |x, y, level, _| {
                    frame.set(x - place.x, y - place.y, level);
                    Ok(())
                },
            )?;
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
                &mut 0,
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
        for first in (0..self.height as usize)
            .step_by(CELL)
            .take(self.cells.len())
        {
            let (block, at) = self.locate(first);
            unsafe {
                image::xp_viewer_packed_rows(
                    &t,
                    0,
                    first as i32,
                    self.width,
                    CELL.min(self.height as usize - first) as i32,
                    self.blocks[block].as_ptr().add(at),
                    0,
                )
            };
        }
        // Dense blocks can span four original blocks after a retry.
        let mut y = self.y;
        for (index, block) in self.blocks.iter().enumerate() {
            if !self.cells.is_empty() {
                break;
            }
            let first = index * self.lines;
            let count = self.lines.min(self.height as usize - first) as i32;
            let rows = (block.len() / self.stride) as i32;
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
                    image::xp_viewer_packed_rows(&t, self.x, y, self.width, rows, block.as_ptr(), 0)
                };
            }
            y += rows;
        }
        if self.mask == 0 && invert {
            for b in unsafe { core::slice::from_raw_parts_mut(t.data, t.len) } {
                *b = !*b;
            }
        }
        Ok(())
    }
}

#[cfg(feature = "display-uc8253")]
pub enum Destination<'a> {
    Dense(&'a mut Frame),
    Slice(&'a mut xp_core::image::overlay::Slice),
}

pub struct Png {
    config: Config,
    height: i32,
}

impl Png {
    /// # Safety
    /// Read and context must remain valid until this dimensions probe returns.
    pub unsafe fn probe(screen: Screen, io: &png::Callbacks) -> Paint<Self> {
        let (mut w, mut h) = (0, 0);
        if !unsafe { png::xp_png_dimensions(io.context, io.read, io.size, &mut w, &mut h) } {
            return Err(Refused);
        }
        Self::new(screen, w as i32, h as i32)
    }

    /// # Safety
    /// The caller opens a fresh PNG for each plane and lends the current
    /// framebuffer and progress callback for that pass only.
    pub unsafe fn buffered(&self, io: &png::Callbacks) -> Paint {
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
        io: &png::Callbacks,
        dest: Destination<'_>,
        scratch: &mut S,
    ) -> Paint {
        struct Loan<'a, S> {
            dest: Destination<'a>,
            scratch: &'a mut S,
            // MAX on the ordinary path. On retry this is the expanded
            // block number, or 12 when only the short tail is needed.
            active: usize,
        }
        unsafe extern "C" fn row<S: Scratch>(ctx: *mut c_void, y: i32) -> *mut u8 {
            let loan = unsafe { &mut *ctx.cast::<Loan<S>>() };
            let frame = match &mut loan.dest {
                Destination::Dense(f) => f,
                Destination::Slice(slice) => {
                    return slice
                        .row(y)
                        .map_or(ptr::null_mut(), |row| row.levels.as_mut_ptr())
                }
            };
            if loan.active <= 12 {
                if !(0..792).contains(&y) {
                    return ptr::null_mut();
                }
                let Ok(b): Result<&mut compact::Blocks, _> = frame.blocks.as_mut_slice().try_into()
                else {
                    return ptr::null_mut();
                };
                let Some(i) = compact::select(b, &mut loan.active, y as usize / 62) else {
                    return ptr::null_mut();
                };
                // The checked portrait geometry gives 62 rows in the
                // working block and 48 in the original tail.
                return b.get_mut(i).map_or(ptr::null_mut(), |v| {
                    v.as_mut_ptr().wrapping_add(y as usize % 62 * 132)
                });
            }
            if frame.ensure(y, loan.scratch).is_err() {
                return ptr::null_mut();
            }
            frame.row(y).as_mut_ptr()
        }
        unsafe extern "C" fn mask<S: Scratch>(ctx: *mut c_void, y: i32) -> *mut u8 {
            let loan = unsafe { &mut *ctx.cast::<Loan<S>>() };
            let f = match &mut loan.dest {
                Destination::Dense(f) => f,
                Destination::Slice(slice) => return slice.coverage().as_mut_ptr(),
            };
            let at = f.lines * f.stride + (y as usize % f.lines) * f.mask;
            f.blocks[y as usize / f.lines].as_mut_ptr().wrapping_add(at)
        }
        scratch.because(Reason::Unreadable);
        let (width, height, masked) = match &dest {
            Destination::Dense(f) => (f.width, f.height, f.mask != 0),
            Destination::Slice(s) => {
                let (w, h) = s.dimensions();
                (w as i32, h as i32, true)
            }
        };
        if (width, height) != (self.config.screen_width, self.config.screen_height) {
            return Err(Refused);
        }
        let coverage = masked.then_some(mask::<S> as unsafe extern "C" fn(_, _) -> _);
        if io.target.is_some() {
            return Err(Refused);
        }
        let mut loan = Loan {
            dest,
            scratch,
            active: usize::MAX,
        };
        let mut window = Vec::new();
        loop {
            let drawn = unsafe {
                png::overlay::draw(
                    io,
                    &self.config,
                    ptr::from_mut(&mut loan).cast(),
                    row::<S>,
                    coverage,
                    (loan.active <= 12).then_some(&mut window),
                )
            };
            let Destination::Dense(frame) = &mut loan.dest else {
                return match drawn {
                    png::Fault::None => Ok(()),
                    png::Fault::Data => Err(Refused),
                    _ => {
                        loan.scratch.because(Reason::Memory);
                        Err(Refused)
                    }
                };
            };
            if loan.active <= 12 {
                if drawn == png::Fault::None {
                    let blocks = frame
                        .blocks
                        .as_mut_slice()
                        .try_into()
                        .map_err(|_| Refused)?;
                    compact::finish(blocks, &mut loan.active, window, loan.scratch)
                        .ok_or(Refused)?;
                    frame.blocks.truncate(10);
                    return Ok(());
                }
                return Err(Refused);
            }
            match drawn {
                png::Fault::None => return Ok(()),
                png::Fault::Data => return Err(Refused),
                png::Fault::Memory | png::Fault::Window => loan.scratch.because(Reason::Memory),
            }
            if drawn != png::Fault::Window
                || !frame.page
                || (frame.width, frame.height) != (528, 792)
            {
                return Err(Refused);
            }
            let blocks = frame
                .blocks
                .as_mut_slice()
                .try_into()
                .map_err(|_| Refused)?;
            compact::begin(blocks).ok_or(Refused)?;
            loan.active = 12;
        }
    }
}
