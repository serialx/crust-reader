#![forbid(unsafe_code)]
use super::{Paint, Plane, Refused, Scratch, Screen};
use core::ops::Range;

// The decoder remains with the file. A placed read uses one contiguous
// allocation for the packed result and the decoder's input row.
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Header {
    pub width: i32,
    pub height: i32,
    pub bpp: u16,
    pub top_down: bool,
    pub row_bytes: usize,
    pub gray: bool,
}

impl Header {
    pub fn matches(self, reopened: Self) -> bool {
        (self.width, self.height, self.bpp) == (reopened.width, reopened.height, reopened.bpp)
    }

    pub(super) fn validate(self) -> Paint {
        if !(1..=2048).contains(&self.width)
            || !(1..=3072).contains(&self.height)
            || !(1..=8192).contains(&self.row_bytes)
        {
            return Err(Refused);
        }
        Ok(())
    }
}

pub trait Bitmap {
    fn header(&self) -> Header;
    fn seek_undithered(&mut self, row: i32) -> Paint;
    fn next(&mut self, packed: &mut [u8], file: &mut [u8]) -> Paint;
}

pub(crate) struct Placed {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
    left: i32,
    top: i32,
    end: i32,
    scale: f32,
    cropped: bool,
}

fn floor(value: f32) -> i32 {
    let integer = value as i32;
    integer - i32::from((integer as f32) > value)
}

impl Placed {
    pub fn new(screen: Screen, h: Header) -> Paint<Self> {
        h.validate()?;
        let p = screen.place(h.width, h.height);
        let left = (h.width as f32 * p.crop_x / 2.0) as i32;
        let top = (h.height as f32 * p.crop_y / 2.0) as i32;
        let scale = 1.0f32
            .min(screen.width as f32 / ((1.0 - p.crop_x) * h.width as f32))
            .min(screen.height as f32 / ((1.0 - p.crop_y) * h.height as f32));
        let width = (screen.width - p.x).min(1 + ((h.width - 2 * left - 1) as f32 * scale) as i32);
        let height =
            (screen.height - p.y).min(1 + ((h.height - 2 * top - 1) as f32 * scale) as i32);
        if p.x < 0 || p.y < 0 || width <= 0 || height <= 0 {
            return Err(Refused);
        }
        Ok(Self {
            x: p.x,
            y: p.y,
            width,
            height,
            left,
            top,
            end: screen.height - p.y,
            scale,
            cropped: p.crop_x != 0.0 || p.crop_y != 0.0,
        })
    }

    pub fn mapped(&self, h: Header) -> bool {
        self.width != h.width || self.height != h.height || self.cropped
    }

    /// Bit `i` is set if source column `i` starts a new screen column.
    #[inline(never)]
    fn advances(&self, columns: usize, bits: &mut [u8; 256]) {
        let mut last = 0;
        for i in 1..columns {
            let x = (i as f32 * self.scale) as i32;
            if x != last {
                bits[i / 8] |= 1 << (i % 8);
            }
            last = x;
        }
    }

    /// Screen row of file row `i`, before `y` is added. None ends the read.
    #[inline(never)]
    fn line(&self, h: &Header, i: i32) -> Option<i32> {
        let logical = if h.top_down { i } else { h.height - 1 - i };
        let dy = floor((logical - self.top) as f32 * self.scale);
        (self.fast(h) || !h.top_down || dy < self.end).then_some(dy)
    }

    /// An uncropped one-bit picture is read to its end.
    fn fast(&self, h: &Header) -> bool {
        h.bpp == 1 && !self.cropped
    }

    /// The row has pixels on the screen.
    #[inline(never)]
    fn shown(&self, h: &Header, i: i32, dy: i32) -> bool {
        i >= self.top && dy >= 0 && dy < self.height && (self.fast(h) || dy < self.end)
    }

    // Starts at file row `next`. If `put` stops the read, that row is in `next`.
    // Keep the 256-byte column map off the file open and panel transfer routes.
    #[inline(never)]
    pub fn read<S: Scratch>(
        &self,
        source: &mut impl Bitmap,
        window: Option<Range<i32>>,
        next: &mut i32,
        white: bool,
        scratch: &mut S,
        mut put: impl FnMut(i32, i32, u8, &mut S) -> Paint,
    ) -> Paint {
        let h = source.header();
        h.validate()?;
        let packed = (h.width as usize).div_ceil(4);
        let mut bytes = super::zeroed(scratch, packed + h.row_bytes)?;
        let (pixels, file) = bytes.split_at_mut(packed);
        let columns = (h.width - 2 * self.left) as usize;
        let mut advances = [0u8; 256];
        self.advances(columns, &mut advances);
        let mut seek = window.is_some() || *next > 0;
        for i in *next..h.height - self.top {
            let Some(dy) = self.line(&h, i) else {
                break;
            };
            if window.as_ref().is_some_and(|r| !r.contains(&(self.y + dy))) {
                continue;
            }
            if seek {
                source.seek_undithered(i)?;
                seek = false;
            }
            source.next(pixels, file)?;
            if !self.shown(&h, i, dy) {
                continue;
            }
            let (row, mut dx) = (i, 0);
            for i in 0..columns {
                dx += i32::from((advances[i / 8] >> (i % 8)) & 1);
                if dx >= self.width {
                    break;
                }
                let col = self.left as usize + i;
                let level = (pixels[col / 4] >> (6 - 2 * (col % 4))) & 3;
                if white || level != 3 {
                    if let Err(stop) = put(self.x + dx, self.y + dy, level, scratch) {
                        *next = row;
                        return Err(stop);
                    }
                }
            }
        }
        Ok(())
    }
}

pub trait Input {
    fn seek(&mut self, at: u32) -> bool;
    fn skip(&mut self, bytes: u32);
    fn byte(&mut self) -> Option<u8>;
    fn read(&mut self, row: &mut [u8]) -> usize;
}

struct Info {
    offset: u32,
    width: i32,
    height: i32,
    top_down: bool,
}

fn header(file: &mut impl Input) -> Option<Info> {
    fn field<const N: usize>(file: &mut impl Input) -> [u8; N] {
        core::array::from_fn(|_| file.byte().unwrap_or(0))
    }
    if !file.seek(0) || field::<2>(file) != *b"BM" {
        return None;
    }
    file.skip(8);
    let offset = u32::from_le_bytes(field(file));
    if u32::from_le_bytes(field(file)) < 40 {
        return None;
    }
    let width = i32::from_le_bytes(field(file));
    let raw = i32::from_le_bytes(field(file));
    let height = raw.checked_abs()?;
    let planes = u16::from_le_bytes(field(file));
    let bpp = u16::from_le_bytes(field(file));
    let compression = u32::from_le_bytes(field(file));
    if planes != 1
        || bpp != 32
        || !matches!(compression, 0 | 3)
        || !(1..=2048).contains(&width)
        || !(1..=3072).contains(&height)
        || !file.seek(offset)
    {
        return None;
    }
    Some(Info {
        offset,
        width,
        height,
        top_down: raw < 0,
    })
}

pub struct Alpha<'a, F> {
    file: &'a mut F,
    info: Info,
    row: super::Vec<u8>,
}

/// None admits the regular BMP parser. A failed scan refuses this file entirely.
pub fn alpha<'a, F: Input>(
    file: &'a mut F,
    scratch: &mut impl Scratch,
) -> Paint<Option<Alpha<'a, F>>> {
    let Some(info) = header(file) else {
        return Ok(None);
    };
    let mut row = super::zeroed(scratch, info.width as usize * 4)?;
    if !file.seek(info.offset) {
        return Err(Refused);
    }
    let mut visible = false;
    let mut translucent = false;
    for _ in 0..info.height {
        if file.read(&mut row) != row.len() {
            return Err(Refused);
        }
        for p in row.as_chunks::<4>().0 {
            visible |= p[3] >= 8;
            translucent |= p[3] < 255;
            if visible && translucent {
                return Ok(Some(Alpha { file, info, row }));
            }
        }
    }
    Ok(None)
}

impl<F: Input> Alpha<'_, F> {
    pub fn draw(
        &mut self,
        screen: Screen,
        plane: Plane,
        absolute: bool,
        mut pixel: impl FnMut(i32, i32, bool),
    ) -> Paint {
        self.read(screen, &mut 0, |x, y, level| {
            let black = match plane {
                Plane::Bw => level < 3,
                Plane::Lsb if absolute => level == 0 || level == 2,
                Plane::Msb if absolute => level == 0 || level == 1,
                Plane::Lsb if level == 1 => false,
                Plane::Msb if matches!(level, 1 | 2) => false,
                _ => return Ok(()),
            };
            pixel(x, y, black);
            Ok(())
        })
    }

    /// A stopped read gave its row buffer back.
    pub fn resume(&mut self, scratch: &mut impl Scratch) -> Paint {
        if self.row.is_empty() {
            self.row = super::zeroed(scratch, self.info.width as usize * 4)?;
        }
        Ok(())
    }

    /// Starts at file row `next`. If `put` stops the read, that row is in `next`
    /// and the row buffer is free for the page.
    pub fn read(
        &mut self,
        screen: Screen,
        next: &mut i32,
        mut put: impl FnMut(i32, i32, u8) -> Paint,
    ) -> Paint {
        use xp_core::image::frame::BAYER;
        let h = &self.info;
        let place = Placed::new(
            screen,
            Header {
                width: h.width,
                height: h.height,
                bpp: 32,
                top_down: h.top_down,
                row_bytes: self.row.len(),
                gray: true,
            },
        )?;
        if !self
            .file
            .seek(h.offset + *next as u32 * self.row.len() as u32)
        {
            return Err(Refused);
        }
        for i in *next..h.height {
            if self.file.read(&mut self.row) != self.row.len() {
                return Err(Refused);
            }
            let logical = if h.top_down { i } else { h.height - 1 - i };
            let y = place.y + floor((logical - place.top) as f32 * place.scale);
            if y >= screen.height || y < 0 {
                if (y >= screen.height) == h.top_down {
                    break;
                }
                continue;
            }
            for col in place.left..h.width - place.left {
                let x = place.x + floor((col - place.left) as f32 * place.scale);
                if x >= screen.width {
                    break;
                }
                let pixel = &self.row[col as usize * 4..];
                if pixel[3] < 8 || pixel[3] <= BAYER[((y & 3) * 4 + (x & 3)) as usize] * 16 {
                    continue;
                }
                let lum =
                    77 * u32::from(pixel[2]) + 150 * u32::from(pixel[1]) + 29 * u32::from(pixel[0]);
                if let Err(stop) = put(x, y, (lum >> 14) as u8) {
                    *next = i;
                    self.row = super::Vec::new();
                    return Err(stop);
                }
            }
        }
        Ok(())
    }
}
