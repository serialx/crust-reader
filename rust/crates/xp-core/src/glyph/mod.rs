#![allow(unsafe_code)]
//! Borrowed glyph rasterization. Coordinates and packed pixels follow GfxRenderer.
mod source;
use crate::font::raw::Glyph;
pub use source::*;

#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct Frame {
    pub x: i32,
    pub y: i32,
    pub dx_x: i32,
    pub dx_y: i32,
    pub dy_x: i32,
    pub dy_y: i32,
}
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct Clip {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}
/// C++ selects the framebuffer or strip before lending this descriptor.
#[repr(C)]
pub struct GlyphTarget {
    pub buffer: *mut u8,
    pub buffer_len: u32,
    pub width: i32,
    pub height: i32,
    pub stride: i32,
    pub origin_y: i32,
    pub rows: i32,
    pub clip: Clip,
    pub orientation: u8,
    pub plane: u8,
    pub absolute: u8,
    /// 2 denotes consecutive LSB/MSB planes on PSRAM text pages.
    pub strip: u8,
    pub scanning: u8,
}
#[repr(u8)]
#[derive(Clone, Copy)]
pub enum Kind {
    Normal,
    Rotated,
    Coverage,
    Bilinear,
}
#[repr(C)]
pub struct Draw {
    pub glyph: Glyph,
    pub x: i32,
    pub y: i32,
    pub ascender: i32,
    pub scale_num: i32,
    pub scale_den: i32,
    pub scale256: i32,
    pub kind: u8,
    pub two_bit: u8,
    pub state: u8,
    pub solid: u8,
}
#[inline(always)]
#[optimize(speed)]
fn clip_axis(base: i32, step: i32, lower: i32, upper: i32, start: &mut i32, end: &mut i32) {
    if step > 0 {
        *start = (*start).max(lower - base);
        *end = (*end).min(upper - base);
    } else {
        *start = (*start).max(base - upper + 1);
        *end = (*end).min(base - lower + 1);
    }
}
#[inline(always)]
#[optimize(speed)]
fn clip_rect(frame: Frame, bounds: Clip, clip: &mut Clip) {
    if frame.dx_x != 0 {
        clip_axis(
            frame.x,
            frame.dx_x,
            bounds.left,
            bounds.right,
            &mut clip.left,
            &mut clip.right,
        );
        clip_axis(
            frame.y,
            frame.dy_y,
            bounds.top,
            bounds.bottom,
            &mut clip.top,
            &mut clip.bottom,
        );
    } else {
        clip_axis(
            frame.x,
            frame.dy_x,
            bounds.left,
            bounds.right,
            &mut clip.top,
            &mut clip.bottom,
        );
        clip_axis(
            frame.y,
            frame.dx_y,
            bounds.top,
            bounds.bottom,
            &mut clip.left,
            &mut clip.right,
        );
    }
}
impl GlyphTarget {
    #[inline(always)]
    fn paired(&self) -> bool {
        cfg!(feature = "paired-gray") && self.strip == 2
    }

    #[optimize(speed)]
    pub fn valid(&self) -> bool {
        self.width > 0
            && self.width <= 65535
            && self.height > 0
            && self.height <= 65535
            && self.stride >= (self.width + 7) / 8
            && self.stride <= 8192
            && self.stride * self.height <= i32::MAX / 8
            && self.origin_y >= 0
            && self.rows >= 0
            && self.rows <= self.height
            && self.origin_y <= self.height - self.rows
            && self.buffer_len >= (self.stride * self.rows) as u32
            && (!self.paired()
                || (self.plane == 1
                    && self.absolute == 0
                    && self.buffer_len >= 2 * (self.stride * self.rows) as u32))
            && self.buffer_len as u64 <= isize::MAX as u64
            && self.orientation < 4
            && self.plane < 3
            && [
                self.clip.left,
                self.clip.top,
                self.clip.right,
                self.clip.bottom,
            ]
            .iter()
            .all(|v| (-1_000_000..=1_000_000).contains(v))
    }
    #[inline]
    #[optimize(speed)]
    fn rotate(&self, x: i32, y: i32) -> (i32, i32) {
        match self.orientation {
            0 => (y, self.height - 1 - x),
            1 => (self.width - 1 - x, self.height - 1 - y),
            2 => (self.width - 1 - y, x),
            _ => (x, y),
        }
    }
    pub fn intersects_strip(&self, x0: i32, y0: i32, x1: i32, y1: i32) -> bool {
        if self.strip == 0 {
            return true;
        }
        let (_, ay) = self.rotate(x0, y0);
        let (_, by) = self.rotate(x1, y1);
        !(ay.max(by) < self.origin_y || ay.min(by) >= self.origin_y + self.rows)
    }
}
pub struct Surface<'a> {
    target: &'a GlyphTarget,
    buffer: &'a mut [u8],
}
impl<'a> Surface<'a> {
    pub fn new(target: &'a GlyphTarget, buffer: &'a mut [u8]) -> Option<Self> {
        (target.valid() && buffer.len() >= target.buffer_len as usize)
            .then_some(Self { target, buffer })
    }
    /// # Safety
    /// target satisfies valid() and buffer covers target.buffer_len bytes.
    /// Geometry and the exclusive buffer loan remain unchanged for the draw.
    #[optimize(speed)]
    pub unsafe fn from_validated(target: &'a GlyphTarget, buffer: &'a mut [u8]) -> Self {
        Self { target, buffer }
    }
    #[inline(always)]
    #[optimize(speed)]
    fn paint(&mut self, destination: i32, ink: u8, levels: u8, clear: bool) {
        if self.target.paired() {
            let msb = if levels == 4 { 6 } else { levels };
            if msb & (1 << ink) != 0 {
                let offset = (self.target.stride * self.target.rows) as usize;
                apply(
                    &mut self.buffer[offset + (destination >> 3) as usize],
                    0x80 >> (destination & 7),
                    clear,
                );
            }
        }
        if levels & (1 << ink) == 0 {
            return;
        }
        let mask = 0x80 >> (destination & 7);
        // bitmap() clips both axes; pixel() checks physical bounds. Both use
        // the validated stride and row band before computing this bit index.
        let byte = unsafe { self.buffer.get_unchecked_mut((destination >> 3) as usize) };
        if clear {
            *byte &= !mask;
        } else {
            *byte |= mask;
        }
    }
    #[inline(always)]
    #[optimize(speed)]
    fn physical_frame(&self, frame: Frame) -> Frame {
        let (x, y) = self.target.rotate(frame.x, frame.y);
        let (xx, xy) = self
            .target
            .rotate(frame.x + frame.dx_x, frame.y + frame.dx_y);
        let (yx, yy) = self
            .target
            .rotate(frame.x + frame.dy_x, frame.y + frame.dy_y);
        Frame {
            x,
            y,
            dx_x: xx - x,
            dx_y: xy - y,
            dy_x: yx - x,
            dy_y: yy - y,
        }
    }
    /// Draw a normal unscaled bitmap whose bearings were applied during placement.
    pub fn draw_bitmap_at(
        &mut self,
        bytes: &[u8],
        x: i16,
        y: i16,
        width: u8,
        height: u8,
        two_bit: bool,
    ) {
        self.draw_placed_bitmap::<false>(bytes, x, y, width, height, two_bit);
    }

    #[optimize(speed)]
    fn ink(&self, two_bit: bool, state: bool) -> (u8, bool) {
        let t = self.target;
        let plane = if t.absolute != 0 { 0 } else { t.plane };
        let levels = if !two_bit {
            2
        } else {
            match plane {
                0 => 0x0e,
                2 => 0x06,
                _ => 0x04,
            }
        };
        let clear = if two_bit && plane != 0 { false } else { state };
        (levels, clear)
    }

    /// Draw a normal unscaled bitmap whose bearings were applied during placement.
    #[inline(always)]
    pub fn draw_placed_bitmap<const PACKED: bool>(
        &mut self,
        bytes: &[u8],
        x: i16,
        y: i16,
        width: u8,
        height: u8,
        two_bit: bool,
    ) {
        let len =
            (usize::from(width) * usize::from(height) * if two_bit { 2 } else { 1 }).div_ceil(8);
        if bytes.len() < len {
            return;
        }
        self.bitmap::<PACKED, PACKED>(
            bytes,
            i32::from(width),
            i32::from(height),
            Frame {
                x: i32::from(x),
                y: i32::from(y),
                dx_x: 1,
                dx_y: 0,
                dy_x: 0,
                dy_y: 1,
            },
            two_bit,
            true,
        );
    }
    /// Coverage is continuous across rows. The caller has applied glyph bearings.
    #[optimize(speed)]
    pub fn placed_ink(
        &mut self,
        bytes: &[u8],
        x: i16,
        y: i16,
        w: u8,
        h: u8,
        two: bool,
        black: bool,
        rotated: bool,
    ) {
        let len = (usize::from(w) * usize::from(h) * if two { 2 } else { 1 }).div_ceil(8);
        if bytes.len() < len {
            return;
        }
        let (dx_x, dx_y, dy_x, dy_y) = if rotated { (0, -1, 1, 0) } else { (1, 0, 0, 1) };
        self.bitmap::<true, false>(
            bytes,
            i32::from(w),
            i32::from(h),
            Frame {
                x: i32::from(x),
                y: i32::from(y),
                dx_x,
                dx_y,
                dy_x,
                dy_y,
            },
            two,
            black,
        );
    }
    #[optimize(speed)]
    fn bitmap<const PACKED: bool, const PLACED: bool>(
        &mut self,
        bitmap: &[u8],
        width: i32,
        height: i32,
        frame: Frame,
        two_bit: bool,
        state: bool,
    ) {
        let mut clip = Clip {
            left: 0,
            top: 0,
            right: width,
            bottom: height,
        };
        // Recorded positions already include the bearings and have unrotated axes.
        let frame = if PLACED {
            Frame {
                x: frame.x,
                y: frame.y,
                dx_x: 1,
                dx_y: 0,
                dy_x: 0,
                dy_y: 1,
            }
        } else {
            frame
        };
        clip_rect(frame, self.target.clip, &mut clip);
        let frame = self.physical_frame(frame);
        let t = self.target;
        clip_rect(
            frame,
            Clip {
                left: 0,
                top: t.origin_y,
                right: t.width,
                bottom: t.origin_y + t.rows,
            },
            &mut clip,
        );
        if clip.left >= clip.right || clip.top >= clip.bottom {
            return;
        }
        let (levels, clear) = self.ink(two_bit, state);
        let stride = t.stride * 8;
        let step_x = frame.dx_y * stride + frame.dx_x;
        let step_y = frame.dy_y * stride + frame.dy_x;
        let start_x = frame.x + clip.left * frame.dx_x + clip.top * frame.dy_x;
        let start_y = frame.y + clip.left * frame.dx_y + clip.top * frame.dy_y;
        let mut row = (start_y - t.origin_y) * stride + start_x;
        let table = match levels {
            4 => &LSB,
            6 => &MSB,
            _ => &BW,
        };
        // The scalar loop decodes each coverage once for both planes.
        let packed = PACKED && !t.paired();
        if packed && step_x.abs() == 1 {
            for y in clip.top..clip.bottom {
                let mut dest = row;
                let mut x = clip.left;
                while x < clip.right {
                    let offset = dest & 7;
                    let room = if step_x > 0 { 8 - offset } else { offset + 1 };
                    let n = room.min(clip.right - x);
                    let bits = coverage::<true>(bitmap, y * width + x, n, two_bit, table);
                    let mask = if step_x > 0 {
                        bits >> offset
                    } else {
                        bits.reverse_bits() << (7 - offset)
                    };
                    apply(&mut self.buffer[(dest >> 3) as usize], mask, clear);
                    x += n;
                    dest += n * step_x;
                }
                row += step_y;
            }
            return;
        }
        if packed {
            let mut y = clip.top;
            while y < clip.bottom {
                let dest = row;
                let offset = dest & 7;
                let room = if step_y > 0 { 8 - offset } else { offset + 1 };
                let n = room.min(clip.bottom - y);
                let mut x = clip.left;
                let mut column = dest;
                while x < clip.right {
                    let cols = 8.min(clip.right - x);
                    // Gather in physical x order, so output bytes need no bit reversal.
                    let first_y = if step_y > 0 { y } else { y + n - 1 };
                    let row_step = if step_y > 0 { width } else { -width };
                    let source = first_y * width + x;
                    if n == 1 {
                        let bits = coverage::<false>(bitmap, source, cols, two_bit, table);
                        let mask = 0x80 >> offset;
                        for bit in 0..cols {
                            if bits & (0x80 >> bit) != 0 {
                                apply(&mut self.buffer[(column >> 3) as usize], mask, clear);
                            }
                            column += step_x;
                        }
                        x += cols;
                        continue;
                    }
                    let mut tile = if two_bit {
                        gather::<true>(bitmap, source, row_step, n, cols, table)
                    } else {
                        gather::<false>(bitmap, source, row_step, n, cols, table)
                    };
                    // Exchange off-diagonal 1-, 2- and 4-bit groups.
                    tile = exchange(tile, 7, 0x00aa00aa00aa00aa);
                    tile = exchange(tile, 14, 0x0000cccc0000cccc);
                    tile = exchange(tile, 28, 0x00000000f0f0f0f0);
                    let shift = if step_y > 0 { offset } else { offset + 1 - n };
                    let mut destination = column;
                    column += cols * step_x;
                    for _ in 0..cols {
                        if tile == 0 {
                            break;
                        }
                        let mask = ((tile >> 56) as u8) >> shift;
                        tile <<= 8;
                        apply(&mut self.buffer[(destination >> 3) as usize], mask, clear);
                        destination += step_x;
                    }
                    x += cols;
                }
                y += n;
                row += n * step_y;
            }
            return;
        }
        for y in clip.top..clip.bottom {
            let mut source = y * width + clip.left;
            let mut dest = row;
            let mut remaining = clip.right - clip.left;
            if two_bit {
                while remaining > 0 && source & 3 != 0 {
                    self.paint(dest, raw(bitmap, source, true), levels, clear);
                    source += 1;
                    dest += step_x;
                    remaining -= 1;
                }
                while remaining >= 4 {
                    // draw() checked the packed extent; source stays inside the glyph clip.
                    let packed = unsafe { *bitmap.get_unchecked((source >> 2) as usize) };
                    self.paint(dest, packed >> 6, levels, clear);
                    self.paint(dest + step_x, (packed >> 4) & 3, levels, clear);
                    self.paint(dest + 2 * step_x, (packed >> 2) & 3, levels, clear);
                    self.paint(dest + 3 * step_x, packed & 3, levels, clear);
                    source += 4;
                    dest += 4 * step_x;
                    remaining -= 4;
                }
            }
            while remaining > 0 {
                self.paint(dest, raw(bitmap, source, two_bit), levels, clear);
                source += 1;
                dest += step_x;
                remaining -= 1;
            }
            row += step_y;
        }
    }
    /// Write one solid pixel through the validated target's clip, rotation and band.
    #[inline]
    pub fn pixel(&mut self, x: i32, y: i32, state: bool) {
        let t = self.target;
        if x < t.clip.left || x >= t.clip.right || y < t.clip.top || y >= t.clip.bottom {
            return;
        }
        let (px, py) = t.rotate(x, y);
        if px < 0 || px >= t.width || py < t.origin_y || py >= t.origin_y + t.rows {
            return;
        }
        self.paint((py - t.origin_y) * t.stride * 8 + px, 1, 2, state);
    }
    #[optimize(speed)]
    pub fn fill(&mut self, x: i32, y: i32, width: i32, height: i32, state: bool) {
        #[cfg(feature = "paired-gray")]
        if self.target.paired() {
            let t = self.target;
            let n = (t.stride * t.rows) as usize;
            let second = GlyphTarget {
                strip: 1,
                plane: 2,
                buffer_len: n as u32,
                buffer: self.buffer[n..].as_mut_ptr(),
                ..*t
            };
            Surface {
                target: &second,
                buffer: &mut self.buffer[n..],
            }
            .fill(x, y, width, height, state);
        }
        let t = self.target;
        if width <= 0 || height <= 0 || t.scanning != 0 {
            return;
        }
        let (sw, sh) = if t.orientation & 1 == 0 {
            (t.height, t.width)
        } else {
            (t.width, t.height)
        };
        let left = 0.max(x).max(t.clip.left);
        let top = 0.max(y).max(t.clip.top);
        let right = sw.min(x + width).min(t.clip.right);
        let bottom = sh.min(y + height).min(t.clip.bottom);
        if left >= right || top >= bottom {
            return;
        }
        let (ax, ay) = t.rotate(left, top);
        let (bx, by) = t.rotate(right - 1, bottom - 1);
        let x0 = ax.min(bx);
        let x1 = ax.max(bx);
        let y0 = ay.min(by).max(t.origin_y);
        let y1 = ay.max(by).min(t.origin_y + t.rows - 1);
        let start = (x0 >> 3) as usize;
        let end = (x1 >> 3) as usize;
        let head = 0xffu8 >> (x0 & 7);
        let tail = 0xffu8 << (7 - (x1 & 7));
        if y0 > y1 {
            return;
        }
        let stride = t.stride as usize;
        let mut row = (y0 - t.origin_y) as usize * stride;
        let limit = (y1 + 1 - t.origin_y) as usize * stride;
        if start == end {
            while row < limit {
                apply(&mut self.buffer[row + start], head & tail, state);
                row += stride;
            }
        } else {
            while row < limit {
                apply(&mut self.buffer[row + start], head, state);
                self.buffer[row + start + 1..row + end].fill(if state { 0 } else { 255 });
                apply(&mut self.buffer[row + end], tail, state);
                row += stride;
            }
        }
    }
    /// Overlay planes already have the background in their monochrome base.
    pub fn css_background(&mut self, x: i32, y: i32, width: i32, height: i32) {
        if self.target.plane == 0 || self.target.absolute != 0 {
            self.shade(x, y, width, height);
        }
    }
    /// Light-gray CSS background, using the renderer's logical 2x2 pattern.
    #[optimize(speed)]
    pub fn shade(&mut self, x: i32, y: i32, width: i32, height: i32) {
        self.patterned_fill::<false, false>(x, y, width, height);
    }
    /// Dark-gray UI fill with its checkerboard anchored in logical coordinates.
    pub fn checkerboard(&mut self, x: i32, y: i32, width: i32, height: i32) {
        self.patterned_fill::<true, false>(x, y, width, height);
    }
    pub fn highlight(&mut self, x: i32, y: i32, width: i32, height: i32) {
        self.patterned_fill::<false, true>(x, y, width, height);
    }
    #[optimize(speed)]
    fn patterned_fill<const CHECKER: bool, const PRESERVE: bool>(
        &mut self,
        x: i32,
        y: i32,
        width: i32,
        height: i32,
    ) {
        #[cfg(feature = "paired-gray")]
        if self.target.paired() {
            let t = self.target;
            let n = (t.stride * t.rows) as usize;
            let second = GlyphTarget {
                strip: 1,
                plane: 2,
                buffer_len: n as u32,
                buffer: self.buffer[n..].as_mut_ptr(),
                ..*t
            };
            Surface {
                target: &second,
                buffer: &mut self.buffer[n..],
            }
            .patterned_fill::<CHECKER, PRESERVE>(x, y, width, height);
        }
        let t = self.target;
        if width <= 0 || height <= 0 || t.scanning != 0 {
            return;
        }
        let (sw, sh) = if t.orientation & 1 == 0 {
            (t.height, t.width)
        } else {
            (t.width, t.height)
        };
        let left = x.max(0).max(t.clip.left);
        let top = y.max(0).max(t.clip.top);
        let right = (x + width).min(sw).min(t.clip.right);
        let bottom = (y + height).min(sh).min(t.clip.bottom);
        if left >= right || top >= bottom {
            return;
        }
        let (ax, ay) = t.rotate(left, top);
        let (bx, by) = t.rotate(right - 1, bottom - 1);
        let (x0, x1) = (ax.min(bx), ax.max(bx));
        let y0 = ay.min(by).max(t.origin_y);
        let y1 = ay.max(by).min(t.origin_y + t.rows - 1);
        if y0 > y1 {
            return;
        }
        let start = (x0 >> 3) as usize;
        let end = (x1 >> 3) as usize;
        let head = 0xffu8 >> (x0 & 7);
        let tail = 0xffu8 << (7 - (x1 & 7));
        let mut patterns = [255u8; 2];
        for (parity, pattern) in patterns.iter_mut().enumerate() {
            let py = y0 + parity as i32;
            for bit in 0..8 {
                let px = start as i32 * 8 + bit;
                let (lx, ly) = match t.orientation {
                    0 => (t.height - 1 - py, px),
                    1 => (t.width - 1 - px, t.height - 1 - py),
                    2 => (py, t.width - 1 - px),
                    _ => (px, py),
                };
                let ink = if CHECKER {
                    (lx ^ ly) & 1 == 0
                } else {
                    lx % 2 == 0 && ly % 2 == 0
                };
                if ink {
                    *pattern &= !(0x80 >> bit);
                }
            }
        }
        for py in y0..=y1 {
            let row = (py - t.origin_y) as usize * t.stride as usize;
            let pattern = patterns[((py - y0) & 1) as usize];
            let masked = |byte: &mut u8, mask: u8| {
                if PRESERVE {
                    *byte &= !mask | pattern;
                } else {
                    *byte = (*byte & !mask) | (pattern & mask);
                }
            };
            if start == end {
                masked(&mut self.buffer[row + start], head & tail);
            } else {
                masked(&mut self.buffer[row + start], head);
                let middle = &mut self.buffer[row + start + 1..row + end];
                if PRESERVE {
                    for b in middle {
                        *b &= pattern;
                    }
                } else {
                    middle.fill(pattern);
                }
                masked(&mut self.buffer[row + end], tail);
            }
        }
    }
    /// Invalid descriptors return false before any writes. No storage is retained.
    #[inline(always)]
    pub fn draw(&mut self, bitmap: &[u8], d: &Draw) -> bool {
        let kind = match d.kind {
            0 => Kind::Normal,
            1 => Kind::Rotated,
            2 => Kind::Coverage,
            3 => Kind::Bilinear,
            _ => return false,
        };
        if ![d.x, d.y, d.ascender]
            .iter()
            .all(|v| (-1_000_000..=1_000_000).contains(v))
        {
            return false;
        }
        let g = d.glyph;
        let w = i32::from(g.width);
        let h = i32::from(g.height);
        let two = d.two_bit != 0;
        let state = d.state != 0;
        if d.solid == 0 && bitmap.len() < ((w * h * (if two { 2 } else { 1 }) + 7) / 8) as usize {
            return false;
        }
        match kind {
            Kind::Normal | Kind::Rotated => {
                let frame = match kind {
                    Kind::Rotated => Frame {
                        x: d.x + d.ascender - i32::from(g.top),
                        y: d.y - i32::from(g.left),
                        dx_x: 0,
                        dx_y: -1,
                        dy_x: 1,
                        dy_y: 0,
                    },
                    _ => Frame {
                        x: d.x + i32::from(g.left),
                        y: d.y - i32::from(g.top),
                        dx_x: 1,
                        dx_y: 0,
                        dy_x: 0,
                        dy_y: 1,
                    },
                };
                let (x0, y0, x1, y1) = if matches!(kind, Kind::Rotated) {
                    (frame.x, frame.y - (w - 1), frame.x + h - 1, frame.y)
                } else {
                    (frame.x, frame.y, frame.x + w - 1, frame.y + h - 1)
                };
                if !self.target.intersects_strip(x0, y0, x1, y1) {
                    return true;
                }
                if d.solid != 0 {
                    self.fill(x0, y0, x1 - x0 + 1, y1 - y0 + 1, state);
                } else {
                    self.bitmap::<false, false>(bitmap, w, h, frame, two, state);
                }
            }
            Kind::Coverage => {
                let n = d.scale_num;
                let den = d.scale_den;
                if !(1..=256).contains(&n) || !(1..=256).contains(&den) {
                    return false;
                }
                let dw = (w * n + den - 1) / den;
                let dh = (h * n + den - 1) / den;
                let x = d.x + i32::from(g.left) * n / den;
                let y = d.y - i32::from(g.top) * n / den;
                if d.solid != 0 {
                    self.fill(x, y, dw, dh, state);
                    return true;
                }
                let (levels, clear) = self.ink(true, state);
                let area = den * den;
                // The part beyond the right or bottom edge contributes white.
                let overlap = |src: i32, dst: i32| {
                    ((src + 1) * n).min((dst + 1) * den) - (src * n).max(dst * den)
                };
                for dy in 0..dh {
                    let sy0 = dy * den / n;
                    let sy1 = h.min((sy0 + 1).max(((dy + 1) * den + n - 1) / n));
                    for dx in 0..dw {
                        let sx0 = dx * den / n;
                        let sx1 = w.min((sx0 + 1).max(((dx + 1) * den + n - 1) / n));
                        let mut coverage = 0;
                        for sy in sy0..sy1 {
                            let wy = overlap(sy, dy);
                            for sx in sx0..sx1 {
                                coverage += sample(bitmap, sy * w + sx, two) * overlap(sx, dx) * wy;
                            }
                        }
                        let level = (2 * coverage + area) / (2 * area);
                        if levels & (1 << level) != 0 {
                            self.pixel(x + dx, y + dy, clear);
                        }
                    }
                }
            }
            Kind::Bilinear => {
                let scale = d.scale256;
                if !(1..=4096).contains(&scale) || d.solid != 0 {
                    return false;
                }
                let dw = (w * scale + 255) / 256;
                let dh = (h * scale + 255) / 256;
                let left = d.x + i32::from(g.left) * scale / 256;
                let top = d.y - i32::from(g.top) * scale / 256;
                let step = (256 << 16) / scale;
                let origin = step / 2 - (1 << 15);
                let at = |x: i32, y: i32| {
                    if x < 0 || y < 0 || x >= w || y >= h {
                        0
                    } else {
                        sample(bitmap, y * w + x, two)
                    }
                };
                for dy in 0..dh {
                    let sy = origin + dy * step;
                    let y0 = sy >> 16;
                    let fy = (sy >> 8) & 255;
                    for dx in 0..dw {
                        let sx = origin + dx * step;
                        let x0 = sx >> 16;
                        let fx = (sx >> 8) & 255;
                        let upper = at(x0, y0) * (256 - fx) + at(x0 + 1, y0) * fx;
                        let lower = at(x0, y0 + 1) * (256 - fx) + at(x0 + 1, y0 + 1) * fx;
                        if (upper * (256 - fy) + lower * fy) * 2 >= 3 * 256 * 256 {
                            self.pixel(left + dx, top + dy, true);
                        }
                    }
                }
            }
        }
        true
    }
}
// Callers bound pos to the glyph extent validated by Surface::draw.
#[inline(always)]
#[optimize(speed)]
fn raw(bitmap: &[u8], pos: i32, two: bool) -> u8 {
    if two {
        (unsafe { *bitmap.get_unchecked((pos >> 2) as usize) } >> (6 - (pos & 3) * 2)) & 3
    } else {
        (unsafe { *bitmap.get_unchecked((pos >> 3) as usize) } >> (7 - (pos & 7))) & 1
    }
}
#[inline(always)]
#[optimize(speed)]
fn exchange(tile: u64, shift: u32, mask: u64) -> u64 {
    let swap = (tile ^ (tile >> shift)) & mask;
    tile ^ swap ^ (swap << shift)
}
const fn selectors(levels: u8) -> [u8; 256] {
    let mut table = [0; 256];
    let mut index = 0;
    while index < 256 {
        let mut result = 0;
        let mut shift = 8;
        while shift != 0 {
            shift -= 2;
            result = (result << 1) | ((levels >> ((index >> shift) & 3)) & 1);
        }
        table[index] = result;
        index += 1;
    }
    table
}
static BW: [u8; 256] = selectors(0xe);
static LSB: [u8; 256] = selectors(0x4);
static MSB: [u8; 256] = selectors(0x6);
// Choose the source depth once per tile. A narrow final column still uses the same transpose.
#[inline(always)]
#[optimize(speed)]
fn gather<const TWO: bool>(
    bitmap: &[u8],
    mut source: i32,
    step: i32,
    rows: i32,
    cols: i32,
    table: &[u8; 256],
) -> u64 {
    let mut tile = 0u64;
    for _ in 0..rows {
        tile = tile << 8 | u64::from(coverage::<false>(bitmap, source, cols, TWO, table));
        source += step;
    }
    tile << ((8 - rows) * 8)
}
/// Left-align up to eight selected pixels from a continuously packed glyph.
#[inline(always)]
#[optimize(speed)]
fn coverage<const MASK: bool>(
    bitmap: &[u8],
    source: i32,
    count: i32,
    two: bool,
    table: &[u8; 256],
) -> u8 {
    let bit = (source as usize) << usize::from(two);
    let index = bit >> 3;
    let offset = bit & 7;
    // Clipping bounds the last bit to the validated source extent.
    let end = offset + ((count as usize) << usize::from(two));
    let mut word = u32::from(unsafe { *bitmap.get_unchecked(index) }) << 16;
    if end > 8 {
        word |= u32::from(unsafe { *bitmap.get_unchecked(index + 1) }) << 8;
    }
    if end > 16 {
        word |= u32::from(unsafe { *bitmap.get_unchecked(index + 2) });
    }
    let packed = (word << offset) >> 8;
    let bits = if two {
        table[(packed >> 8) as u8 as usize] << 4 | table[packed as u8 as usize]
    } else {
        (packed >> 8) as u8
    };
    // Transposed tiles only consume the first count columns.
    if MASK {
        bits & (0xff << (8 - count))
    } else {
        bits
    }
}
fn sample(bitmap: &[u8], pos: i32, two: bool) -> i32 {
    let r = raw(bitmap, pos, two);
    i32::from(if two { r } else { r * 3 })
}
#[inline(always)]
#[optimize(speed)]
fn apply(byte: &mut u8, mask: u8, clear: bool) {
    if clear {
        *byte &= !mask;
    } else {
        *byte |= mask;
    }
}

#[cfg(test)]
mod tests;

const _: () = {
    use core::mem::{offset_of, size_of};
    let narrow = size_of::<usize>() == 4;
    assert!(size_of::<Draw>() == 44);
    assert!(offset_of!(Draw, x) == 16);
    assert!(offset_of!(Draw, kind) == 40);
    assert!(size_of::<Clip>() == 16);
    assert!(size_of::<PageEntry>() == 12);
    assert!(size_of::<GlyphTarget>() == if narrow { 52 } else { 56 });
    assert!(offset_of!(GlyphTarget, clip) == if narrow { 28 } else { 32 });
    assert!(offset_of!(GlyphTarget, orientation) == if narrow { 44 } else { 48 });
    assert!(size_of::<BitmapSource>() == if narrow { 40 } else { 64 });
    assert!(offset_of!(BitmapSource, font) == if narrow { 8 } else { 16 });
    assert!(offset_of!(BitmapSource, slots) == if narrow { 20 } else { 32 });
    assert!(offset_of!(BitmapSource, overflow_first) == if narrow { 28 } else { 48 });
    assert!(size_of::<PageSlot>() == if narrow { 16 } else { 32 });
    assert!(size_of::<Bitmap>() == if narrow { 8 } else { 16 });
};
