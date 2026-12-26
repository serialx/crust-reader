#![forbid(unsafe_code)]
//! BMP reader for covers, sleep pictures and the picture viewer.
//!
//! The caller keeps the file. Every call that touches it borrows it, so the
//! reader can live beside a HAL handle without a second owner.
use super::Vec;
pub mod convert;
use crate::gif::bmp::{finish_row, pack_span};

pub const MAX_WIDTH: i32 = 2048;
pub const MAX_HEIGHT: i32 = 3072;
/// Read-ahead limit. A wider row is read alone.
const WINDOW: usize = 8192;
#[cfg(feature = "s3-images")]
const CHUNK: usize = 128; // One full 1-bit SIMD block.
#[cfg(not(feature = "s3-images"))]
const CHUNK: usize = 32;

/// The file calls of one BMP. A failed `skip` is not reported: the next field
/// is then read from the old position, and an early end reads as zero bytes.
pub trait File {
    fn is_open(&mut self) -> bool;
    fn seek(&mut self, at: u64) -> bool;
    fn skip(&mut self, bytes: u32);
    fn byte(&mut self) -> Option<u8>;
    fn read(&mut self, dest: &mut [u8]) -> usize;
    fn size(&mut self) -> u64;
    fn log(&mut self, _: Log, _: u32) {}
}

#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Log {
    /// The window was refused; `value` is its size. Rows are read one by one.
    Window,
    Ditherer,
    /// The converter refused the source; `value` is the `Error`.
    Source,
    ConvertBuffers,
    ConvertDitherer,
    ConvertHeader,
    SourceRow,
    ConvertWrite,
}

/// The numbers are the stored order of the C++ `BmpReaderError`; zero is success.
#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    FileInvalid = 1,
    SeekStart,
    NotBmp,
    DibTooSmall,
    BadPlanes,
    UnsupportedBpp,
    UnsupportedCompression,
    BadDimensions,
    ImageTooLarge,
    PaletteTooLarge,
    SeekPixels,
    BufferTooSmall,
    RowMemory,
    ShortRow,
    DitherMemory,
}

impl Error {
    pub fn is_memory(self) -> bool {
        matches!(self, Self::RowMemory | Self::DitherMemory)
    }
}

pub type Result<T = ()> = core::result::Result<T, Error>;

pub fn zeros<T: Default + Clone>(count: usize) -> Option<Vec<T>> {
    let mut data = Vec::new();
    data.try_reserve_exact(count).ok()?;
    data.resize(count, T::default());
    Some(data)
}

/// Three Atkinson error rows of `width + 4`.
pub(super) struct Dither {
    pub errors: Vec<i16>,
    pub row: usize,
}

impl Dither {
    /// The record has its own block, taken before the rows.
    pub fn new(width: usize) -> Option<Vec<Self>> {
        let mut owner = Vec::new();
        owner.try_reserve_exact(1).ok()?;
        owner.push(Self {
            errors: Vec::new(),
            row: 0,
        });
        owner[0].errors = zeros((width + 4) * 3)?;
        Some(owner)
    }

    /// Dither the pixels from `first` into a cleared row. The reader and the
    /// converter share this one copy of the loop.
    #[inline(never)]
    #[optimize(speed)]
    pub fn span(
        &mut self,
        packed: &mut [u8],
        width: usize,
        first: usize,
        gray: &[u8],
        one_bit: bool,
        panel: Option<[u8; 4]>,
    ) {
        let span = first..first + gray.len();
        let mut gray = gray.iter();
        pack_span(
            packed,
            &mut self.errors,
            self.row,
            width,
            span,
            one_bit,
            panel,
            |_| gray.next().map_or(0, |&gray| gray),
        );
    }

    pub fn finish(&mut self, width: usize) {
        finish_row(&mut self.errors, &mut self.row, width);
    }
}

/// C++ reads the leading fields through `XpBitmap`.
#[repr(C)]
pub struct Reader {
    pub width: i32,
    pub height: i32,
    pub row_bytes: i32,
    pub bpp: u16,
    pub top_down: bool,
    /// Every palette entry is close to one of the four panel levels.
    pub native: bool,
    dithering: bool,
    window_failed: bool,
    offset: u32,
    panel: Option<[u8; 4]>,
    palette: [u8; 256],
    window: Vec<u8>,
    filled: usize,
    used: usize,
    dither: Vec<Dither>,
}

fn field<const N: usize>(file: &mut impl File) -> [u8; N] {
    let mut bytes = [0; N];
    for byte in &mut bytes {
        *byte = file.byte().unwrap_or(0);
    }
    bytes
}

fn long(file: &mut impl File) -> u32 {
    u32::from_le_bytes(field(file))
}

fn short(file: &mut impl File) -> u16 {
    u16::from_le_bytes(field(file))
}

#[inline(always)]
fn luminance(b: u8, g: u8, r: u8) -> u8 {
    ((77 * u32::from(r) + 150 * u32::from(g) + 29 * u32::from(b)) >> 8) as u8
}

impl Reader {
    /// `panel` holds the gray levels of the panel; without it the dithering
    /// uses the older, slightly darker thresholds.
    pub const fn new(dithering: bool, panel: Option<[u8; 4]>) -> Self {
        Self {
            width: 0,
            height: 0,
            row_bytes: 0,
            bpp: 0,
            top_down: false,
            native: false,
            dithering,
            window_failed: false,
            offset: 0,
            panel,
            palette: [0; 256],
            window: Vec::new(),
            filled: 0,
            used: 0,
            dither: Vec::new(),
        }
    }

    /// A reader in its own block. Its first copy leaves the stack here.
    #[inline(never)]
    pub fn owned(dithering: bool, panel: Option<[u8; 4]>) -> Option<Vec<Self>> {
        let mut owner = Vec::new();
        owner.try_reserve_exact(1).ok()?;
        owner.push(Self::new(dithering, panel));
        Some(owner)
    }

    pub fn one_bit(&self) -> bool {
        self.bpp == 1
    }

    pub fn gray(&self) -> bool {
        self.bpp > 1
    }

    /// Bytes of one packed two-bit row.
    pub fn packed_bytes(&self) -> usize {
        (self.width.max(0) as usize).div_ceil(4)
    }

    /// Bytes of one row in the file.
    pub fn file_bytes(&self) -> usize {
        self.row_bytes.max(0) as usize
    }

    fn forget_window(&mut self) {
        self.filled = 0;
        self.used = 0;
    }

    pub fn parse(&mut self, file: &mut impl File) -> Result {
        self.dither = Vec::new();
        self.forget_window();
        self.window_failed = false;
        self.row_bytes = 0; // No rows until the header is good.
        if !file.is_open() {
            return Err(Error::FileInvalid);
        }
        if !file.seek(0) {
            return Err(Error::SeekStart);
        }
        if field(file) != *b"BM" {
            return Err(Error::NotBmp);
        }
        file.skip(8);
        self.offset = long(file);
        let info_bytes = long(file);
        if info_bytes < 40 {
            return Err(Error::DibTooSmall);
        }
        self.width = long(file) as i32;
        let height = long(file) as i32;
        self.top_down = height < 0;
        // i32::MIN stays negative and is refused below.
        self.height = height.wrapping_abs();
        let planes = short(file);
        self.bpp = short(file);
        let compression = long(file);
        if planes != 1 {
            return Err(Error::BadPlanes);
        }
        if !matches!(self.bpp, 1 | 2 | 4 | 8 | 24 | 32) {
            return Err(Error::UnsupportedBpp);
        }
        // Bit fields are common for BGRA masks.
        if compression != 0 && (self.bpp, compression) != (32, 3) {
            return Err(Error::UnsupportedCompression);
        }
        file.skip(12); // Picture bytes and resolution.
        let mut colors = long(file) as usize;
        if colors == 0 && self.bpp <= 8 {
            colors = 1 << self.bpp;
        }
        if colors > 256 {
            return Err(Error::PaletteTooLarge);
        }
        file.skip(4); // Important colors.
        if self.width <= 0 || self.height <= 0 {
            return Err(Error::BadDimensions);
        }
        if self.width > MAX_WIDTH || self.height > MAX_HEIGHT {
            return Err(Error::ImageTooLarge);
        }
        self.row_bytes = (self.width * i32::from(self.bpp) + 31) / 32 * 4;
        for (i, entry) in self.palette.iter_mut().enumerate() {
            *entry = i as u8;
        }
        if colors > 0 {
            if !file.seek(14 + u64::from(info_bytes)) {
                return Err(Error::SeekPixels);
            }
            for entry in &mut self.palette[..colors] {
                let mut color = [0; 4];
                if file.read(&mut color) != 4 {
                    return Err(Error::ShortRow);
                }
                *entry = luminance(color[0], color[1], color[2]);
            }
        }
        if !file.seek(self.offset.into()) {
            return Err(Error::SeekPixels);
        }
        self.native = self.bpp <= 2
            || self.bpp <= 8
                && self.palette[..colors]
                    .iter()
                    .all(|&gray| gray.abs_diff((gray >> 6) * 85) <= 21);
        self.set_dithering(file, self.dithering)
    }

    pub fn set_dithering(&mut self, file: &mut impl File, enabled: bool) -> Result {
        self.dithering = enabled;
        if !enabled {
            self.dither = Vec::new();
        } else if !self.native && self.dither.is_empty() {
            let Some(dither) = Dither::new(self.width.max(0) as usize) else {
                file.log(Log::Ditherer, 0);
                return Err(Error::DitherMemory);
            };
            self.dither = dither;
        }
        Ok(())
    }

    /// Copy the next file row to `row`. One file read serves many short rows.
    fn serve(&mut self, file: &mut impl File, row: &mut [u8]) -> Result {
        let bytes = row.len();
        let capacity = bytes.max((bytes * 128).min(WINDOW));
        if !self.window_failed && self.window.len() < capacity {
            // A reused reader can meet a wider picture. The old window stays
            // until the larger one exists.
            if let Some(window) = zeros(capacity) {
                self.window = window;
                self.forget_window();
            } else {
                file.log(Log::Window, capacity as u32);
                self.window_failed = true;
            }
        }
        if self.window_failed {
            return if file.read(row) == bytes {
                Ok(())
            } else {
                Err(Error::ShortRow)
            };
        }
        if self.used + bytes > self.filled {
            // The file is already past the unused tail, so keep it.
            self.window.copy_within(self.used..self.filled, 0);
            self.filled -= self.used;
            self.used = 0;
            let free = &mut self.window[self.filled..];
            if !free.is_empty() {
                let room = free.len();
                self.filled += file.read(free).min(room);
            }
            if self.filled < bytes {
                return Err(Error::ShortRow);
            }
        }
        row.copy_from_slice(&self.window[self.used..self.used + bytes]);
        self.used += bytes;
        Ok(())
    }

    /// Brightness of the pixels from `first`, which starts on a file byte.
    #[optimize(speed)]
    fn gray_span(&self, row: &[u8], first: usize, gray: &mut [u8]) {
        let bits = usize::from(self.bpp);
        let row = &row[first * bits / 8..];
        match bits {
            #[cfg(feature = "s3-images")]
            24 => super::accelerated::bgr(row, gray),
            #[cfg(not(feature = "s3-images"))]
            24 => {
                for (gray, p) in gray.iter_mut().zip(row.as_chunks::<3>().0) {
                    *gray = luminance(p[0], p[1], p[2]);
                }
            }
            32 => {
                for (gray, p) in gray.iter_mut().zip(row.as_chunks::<4>().0) {
                    *gray = luminance(p[0], p[1], p[2]);
                }
            }
            8 => {
                for (gray, &index) in gray.iter_mut().zip(row) {
                    *gray = self.palette[usize::from(index)];
                }
            }
            #[cfg(feature = "s3-images")]
            _ => {
                super::accelerated::indices(row, gray, self.bpp as u8);
                for gray in gray {
                    *gray = self.palette[usize::from(*gray)];
                }
            }
            #[cfg(not(feature = "s3-images"))]
            _ => {
                for (pixels, &byte) in gray.chunks_mut(8 / bits).zip(row) {
                    let mut byte = u32::from(byte);
                    for gray in pixels {
                        byte <<= bits;
                        *gray = self.palette[(byte >> 8) as usize];
                        byte &= 0xff;
                    }
                }
            }
        }
    }

    /// The next row in file order: two bits per pixel, 0 = black, 3 = white.
    /// `row` receives the bytes of the file row.
    #[optimize(speed)]
    pub fn next_row(&mut self, file: &mut impl File, packed: &mut [u8], row: &mut [u8]) -> Result {
        let width = self.width.max(0) as usize;
        let (Some(packed), Some(row)) = (
            packed.get_mut(..width.div_ceil(4)),
            row.get_mut(..self.file_bytes()),
        ) else {
            return Err(Error::BufferTooSmall);
        };
        if row.is_empty() {
            return Err(Error::UnsupportedBpp); // No picture was parsed.
        }
        self.serve(file, row)?;
        if !self.expand(packed, row) {
            self.quantize(packed, row);
        }
        Ok(())
    }

    /// Rows that need the brightness of each pixel. The pixel buffer is not on
    /// the stack while the file is read.
    #[inline(never)]
    #[optimize(speed)]
    fn quantize(&mut self, packed: &mut [u8], row: &[u8]) {
        let width = self.width.max(0) as usize;
        let mut gray = [0u8; CHUNK];
        packed.fill(0);
        for first in (0..width).step_by(CHUNK) {
            let count = CHUNK.min(width - first);
            self.gray_span(row, first, &mut gray[..count]);
            if let Some(dither) = self.dither.first_mut() {
                dither.span(packed, width, first, &gray[..count], false, self.panel);
            } else {
                let native = self.native;
                for (packed, gray) in packed[first / 4..].iter_mut().zip(gray[..count].chunks(4)) {
                    for (i, &gray) in gray.iter().enumerate() {
                        let level = if native {
                            gray >> 6
                        } else {
                            // Tuned for the X4 panel.
                            u8::from(gray >= 45) + u8::from(gray >= 70) + u8::from(gray >= 140)
                        };
                        *packed |= level << (6 - 2 * i);
                    }
                }
            }
        }
        if let Some(dither) = self.dither.first_mut() {
            dither.finish(width);
        }
    }

    /// Rows that need no brightness for each pixel. Four bits of a one-bit row
    /// become one output byte through a small table; a two-bit row whose palette
    /// is black, dark, light, white is already in the output form.
    #[inline(never)]
    #[optimize(speed)]
    fn expand(&self, packed: &mut [u8], row: &[u8]) -> bool {
        let level = |index: usize| self.palette[index & 3] >> 6;
        if self.bpp == 1 {
            let mut table = [0; 16];
            for (n, entry) in table.iter_mut().enumerate() {
                *entry = level(n >> 3) << 6
                    | level(n >> 2 & 1) << 4
                    | level(n >> 1 & 1) << 2
                    | level(n & 1);
            }
            for (pair, &bits) in packed.chunks_mut(2).zip(row) {
                pair[0] = table[usize::from(bits >> 4)];
                if let Some(low) = pair.get_mut(1) {
                    *low = table[usize::from(bits & 15)];
                }
            }
        } else if self.bpp == 2 && (0..4).all(|i| usize::from(level(i)) == i) {
            packed.copy_from_slice(&row[..packed.len()]);
        } else {
            return false;
        }
        let tail = self.width as usize % 4;
        if let (1.., Some(last)) = (tail, packed.last_mut()) {
            *last &= 0xffu8 << (8 - 2 * tail);
        }
        true
    }

    /// Brightness of picture row `y` (0 = top). The dithering state stays.
    pub fn gray_row(
        &mut self,
        file: &mut impl File,
        y: i32,
        gray: &mut [u8],
        row: &mut [u8],
    ) -> Result {
        if !(0..self.height).contains(&y) {
            return Err(Error::SeekPixels);
        }
        let (Some(gray), Some(row)) = (
            gray.get_mut(..self.width.max(0) as usize),
            row.get_mut(..self.file_bytes()),
        ) else {
            return Err(Error::BufferTooSmall);
        };
        if row.is_empty() {
            return Err(Error::UnsupportedBpp);
        }
        self.forget_window();
        let index = if self.top_down {
            y
        } else {
            self.height - 1 - y
        };
        if !file.seek(u64::from(self.offset) + index as u64 * row.len() as u64) {
            return Err(Error::SeekPixels);
        }
        if file.read(row) != row.len() {
            return Err(Error::ShortRow);
        }
        self.gray_span(row, 0, gray);
        Ok(())
    }

    /// Make `next_row` continue at file row `index`. A dithered row needs all
    /// the rows before it, so this is only for undithered pictures.
    pub fn seek_row(&mut self, file: &mut impl File, index: i32) -> bool {
        if self.dithering || !(0..self.height).contains(&index) || self.row_bytes <= 0 {
            return false;
        }
        let at = u64::from(self.offset) + index as u64 * self.row_bytes as u64;
        if at > u32::MAX.into() || !file.seek(at) {
            return false;
        }
        self.forget_window();
        true
    }

    pub fn rewind(&mut self, file: &mut impl File) -> Result {
        self.forget_window();
        if !file.seek(self.offset.into()) {
            return Err(Error::SeekPixels);
        }
        if let Some(dither) = self.dither.first_mut() {
            dither.errors.fill(0);
        }
        Ok(())
    }

    pub fn complete(&self, file: &mut impl File) -> bool {
        u64::from(self.offset) + self.file_bytes() as u64 * self.height.max(0) as u64 <= file.size()
    }
}
