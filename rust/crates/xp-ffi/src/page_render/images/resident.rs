//! A complete cache payload stays borrowed by the band painter until detach.
extern crate alloc;
use super::*;
use alloc::vec::Vec;
use xp_core::assets::image::{cache_path, State};
use xp_core::image::frame::Writer;
#[path = "resident/history.rs"]
pub(crate) mod history;
#[path = "resident/recovery.rs"]
mod recovery;

#[derive(Clone, Copy)]
pub(crate) struct Placement<'a> {
    pub(crate) on_screen: bool,
    pub(crate) path: &'a [u8],
    pub(crate) source: &'a [u8],
    pub(crate) x: i32,
    pub(crate) y: i32,
    pub(crate) width: i32,
    pub(crate) height: i32,
}

impl<'a> Placement<'a> {
    #[inline(never)]
    pub(crate) fn read_page(arena: &'a [u8], left: i32, top: i32) -> Result<Vec<Self>, LoadError> {
        let page = xp_core::page::Page::open(arena).map_err(|_| LoadError::Unavailable)?;
        let target =
            unsafe { crate::page_render::gray::snapshot() }.ok_or(LoadError::Unavailable)?;
        let (w, h) = if target.glyphs.orientation & 1 == 0 {
            (
                i32::from(target.glyphs.height),
                i32::from(target.glyphs.width),
            )
        } else {
            (
                i32::from(target.glyphs.width),
                i32::from(target.glyphs.height),
            )
        };
        let mut placements = Vec::new();
        for index in 0..page.element_count() {
            let element = page.element(index).map_err(|_| LoadError::Unavailable)?;
            if element.tag().map_err(|_| LoadError::Unavailable)? != 2 {
                continue;
            }
            let (path, source, width, height) =
                element.image().map_err(|_| LoadError::Unavailable)?;
            let (x, y) = element.position().map_err(|_| LoadError::Unavailable)?;
            let (x, y) = (left + i32::from(x), top + i32::from(y));
            let (width, height) = (i32::from(width), i32::from(height));
            if width <= 0 || height <= 0 {
                return Err(LoadError::Unavailable);
            }
            placements
                .try_reserve(1)
                .map_err(|_| LoadError::Allocation)?;
            placements.push(Placement {
                on_screen: x >= 0 && y >= 0 && x + width <= w && y + height <= h,
                path,
                source,
                x,
                y,
                width,
                height,
            });
        }
        if placements.is_empty() {
            return Err(LoadError::Unavailable);
        }
        Ok(placements)
    }

    #[inline(never)]
    pub(crate) fn decode_missing(placements: &[Self]) -> Result<(), LoadError> {
        let mut target =
            unsafe { crate::page_render::gray::snapshot() }.ok_or(LoadError::Unavailable)?;
        for p in placements {
            if p.on_screen && unsafe { super::needs_decode(p.path, p.width, p.height) } {
                unsafe { p.decode(&mut target)? };
            }
        }
        Ok(())
    }

    pub(crate) unsafe fn placeholder(&self, target: &Target) {
        super::placeholder(target, self.x, self.y, self.width, self.height);
    }

    // The ordinary asset owner retains failed paths. No target pixels are needed for cache creation.
    #[inline(never)]
    pub(crate) unsafe fn decode(&self, target: &mut Target) -> Result<(), LoadError> {
        let t = &mut target.glyphs;
        let (screen_width, screen_height) = if t.orientation & 1 == 0 {
            (t.height, t.width)
        } else {
            (t.width, t.height)
        };
        t.buffer = core::ptr::NonNull::<u8>::dangling().as_ptr();
        t.buffer_len = 0;
        t.rows = 0;
        let mut file = core::pin::pin!(File {
            storage: FileStorage {
                words: [MaybeUninit::uninit(); if size_of::<usize>() == 4 { 3 } else { 8 }],
            },
            pinned: PhantomPinned,
        });
        let mut io = Physical {
            target: Some(target),
            image: Image {
                path: self.path.as_ptr(),
                path_len: self.path.len(),
                source: self.source.as_ptr(),
                source_len: self.source.len(),
                x: self.x,
                y: self.y,
                width: self.width,
                height: self.height,
            },
            file: file.as_mut(),
            cache: c"".as_ptr().cast(),
            initialized: false,
            shortage: false,
            retry_shortage: true,
            dither_images: false,
            write_cache: true,
        };
        io.scalar(FileOp::Init, 0);
        io.initialized = true;
        crate::assets::render_image(
            self.path,
            Config {
                x: self.x,
                y: self.y,
                width: self.width,
                height: self.height,
                screen_width,
                screen_height,
                scanning: false,
                intersects: true,
            },
            &mut io,
        );
        if io.shortage {
            Err(LoadError::Allocation)
        } else {
            Ok(())
        }
    }
}

pub(crate) enum LoadError {
    Unavailable,
    Allocation,
}

pub(crate) struct ResidentImage {
    chunks: Vec<Vec<u8>>,
    monochrome: bool,
    x: i32,
    y: i32,
    width: usize,
    stride: usize,
    rows_per_chunk: usize,
    pub(crate) bottom: i32,
}

// The longest C3 row is 800 pixels on X4 in landscape.
const MAX_ROW_BYTES: usize = 800 / 4;

impl ResidentImage {
    pub(crate) fn load_overlay(
        placements: &[Placement<'_>],
        layout: u32,
        dither: bool,
    ) -> Result<Vec<Self>, LoadError> {
        Self::load_for_page(placements, layout, dither, true, None)
    }

    // Off the frame of load_for_page(), which stays below a whole decode.
    #[inline(never)]
    fn load_or_recover(
        placement: &Placement<'_>,
        dither: bool,
        expected: Option<u32>,
    ) -> Result<Self, LoadError> {
        match Self::load_known(placement, dither, expected) {
            Err(LoadError::Unavailable) => recovery::recover(placement, dither, expected),
            result => result,
        }
    }

    #[inline(never)]
    fn load_known(
        placement: &Placement<'_>,
        dither: bool,
        expected: Option<u32>,
    ) -> Result<Self, LoadError> {
        let mut receipt = MonoReceipt {
            dither,
            hash: 2166136261,
        };
        let image = Self::load(placement, usize::MAX, Some(&mut receipt))?;
        if expected.is_none_or(|value| value == receipt.hash) {
            Ok(image)
        } else {
            Err(LoadError::Unavailable)
        }
    }

    pub(crate) fn load_for_page(
        placements: &[Placement<'_>],
        layout: u32,
        dither: bool,
        overlay: bool,
        single: Option<u32>,
    ) -> Result<Vec<Self>, LoadError> {
        let mut images = Vec::new();
        images
            .try_reserve_exact(placements.len())
            .map_err(|_| LoadError::Allocation)?;
        for (index, placement) in placements.iter().enumerate() {
            let expected = history::expected(layout, index, placements.len(), single);
            if expected.is_none() && !overlay {
                return Err(LoadError::Unavailable);
            }
            let image = match Self::load_or_recover(placement, dither, expected) {
                Ok(image) => image,
                Err(LoadError::Allocation) => return Err(LoadError::Allocation),
                Err(LoadError::Unavailable) if !overlay => return Err(LoadError::Unavailable),
                Err(LoadError::Unavailable) => Self {
                    chunks: Vec::new(),
                    monochrome: true,
                    x: placement.x,
                    y: placement.y,
                    width: placement.width as usize,
                    stride: 0,
                    rows_per_chunk: 0,
                    bottom: placement.y + placement.height,
                },
            };
            images.push(image);
        }
        Ok(images)
    }

    #[inline(never)]
    pub(crate) fn load_page(
        placements: &[Placement<'_>],
        max_bytes: usize,
    ) -> Result<Vec<Self>, LoadError> {
        let mut images = Vec::new();
        images
            .try_reserve_exact(placements.len())
            .map_err(|_| LoadError::Allocation)?;
        let mut remaining = max_bytes;
        for p in placements {
            let image = Self::load(p, remaining, None)?;
            remaining -= image.payload_bytes();
            images.push(image);
        }
        Ok(images)
    }

    pub(crate) fn is_placeholder(&self) -> bool {
        self.width != 0 && self.chunks.is_empty()
    }

    pub(crate) fn fingerprint(&self) -> u32 {
        let mut hash = 2166136261u32;
        for value in [
            self.width as u32,
            (self.bottom - self.y) as u32,
            self.stride as u32,
        ] {
            hash = (hash ^ value).wrapping_mul(16_777_619);
        }
        for chunk in &self.chunks {
            for byte in chunk {
                hash = (hash ^ u32::from(*byte)).wrapping_mul(16_777_619);
            }
        }
        hash
    }

    fn payload_bytes(&self) -> usize {
        self.width.div_ceil(4) * (self.bottom - self.y) as usize
    }

    fn load(
        placement: &Placement<'_>,
        remaining: usize,
        mut mono: Option<&mut MonoReceipt>,
    ) -> Result<Self, LoadError> {
        let Placement {
            path,
            x,
            y,
            width,
            height,
            ..
        } = *placement;
        if !placement.on_screen {
            // The asset renderer skips an image extending beyond the logical screen.
            if let Some(receipt) = &mut mono {
                receipt.dimensions(0, 0, 0);
            }
            return Ok(Self {
                monochrome: mono.is_some(),
                chunks: Vec::new(),
                x,
                y,
                width: 0,
                stride: 0,
                rows_per_chunk: 0,
                bottom: y,
            });
        }
        let path = cache_path(path).ok_or(LoadError::Allocation)?;
        let mut file = core::pin::pin!(File {
            storage: FileStorage {
                words: [MaybeUninit::uninit(); if size_of::<usize>() == 4 { 3 } else { 8 }]
            },
            pinned: PhantomPinned,
        });
        let mut io = Physical {
            target: None,
            image: probe_image(&path),
            file: file.as_mut(),
            cache: path.as_ptr(),
            initialized: false,
            shortage: false,
            retry_shortage: true,
            dither_images: false,
            write_cache: true,
        };
        io.scalar(FileOp::Init, 0);
        io.initialized = true;
        if !io.open_cache(&path) {
            return Err(LoadError::Unavailable);
        }
        let (w, h) = State::header(&mut io, width, height).ok_or(LoadError::Unavailable)?;
        let stride = w.div_ceil(4);
        if stride > MAX_ROW_BYTES || stride * h > remaining {
            return Err(LoadError::Unavailable);
        }
        // Keep rows whole, and fit the observed 14,324-byte largest JPEG free block.
        let rows_per_chunk = 8192 / stride;
        let output_stride = if mono.is_some() {
            w.div_ceil(8)
        } else {
            stride
        };
        if let Some(receipt) = &mut mono {
            receipt.dimensions(w, h as i32, stride);
        }
        let mut chunks = Vec::new();
        chunks
            .try_reserve_exact(h.div_ceil(rows_per_chunk))
            .map_err(|_| LoadError::Allocation)?;
        for row in (0..h).step_by(rows_per_chunk) {
            let len = (h - row).min(rows_per_chunk) * output_stride;
            let mut bytes = Vec::new();
            bytes
                .try_reserve_exact(len)
                .map_err(|_| LoadError::Allocation)?;
            bytes.resize(len, 0);
            if let Some(receipt) = &mut mono {
                receipt.read_rows(&mut io, &mut bytes, x, y + row as i32, w)?;
            } else if io.read(&mut bytes) != len {
                return Err(LoadError::Unavailable);
            }
            chunks.push(bytes);
        }
        Ok(Self {
            chunks,
            monochrome: mono.is_some(),
            x,
            y,
            width: w,
            stride: output_stride,
            rows_per_chunk,
            bottom: y + h as i32,
        })
    }

    pub(crate) unsafe fn paint(&self, target: &Target, dither: bool) {
        if self.width != 0 && self.chunks.is_empty() {
            return super::placeholder(
                target,
                self.x,
                self.y,
                self.width as i32,
                self.bottom - self.y,
            );
        }
        let g = &target.glyphs;
        if dither && g.plane != 0 {
            return;
        }
        let image_target = ImageTarget {
            data: g.buffer,
            len: g.buffer_len as usize,
            stride: g.stride,
            origin: g.origin_y,
            rows: g.rows,
            width: g.width,
            height: g.height,
            mode: if dither {
                xp_core::image::frame::MODE_DITHER_BW
            } else {
                g.plane
            },
            orientation: g.orientation,
            absolute: g.absolute,
        };
        if g.buffer.is_null() {
            return;
        }
        if !xp_core::image::span::paint(
            &image_target,
            slice::from_raw_parts_mut(g.buffer, g.buffer_len as usize),
            &self.chunks,
            self.x as usize,
            self.y as usize,
            self.width,
            if self.monochrome {
                xp_core::image::span::Packing::Ink
            } else {
                xp_core::image::span::Packing::Levels
            },
        ) {
            let mut writer = Writer::new(image_target);
            for (i, chunk) in self.chunks.iter().enumerate() {
                let y = self.y + (i * self.rows_per_chunk) as i32;
                for (dy, row) in chunk.chunks_exact(self.stride).enumerate() {
                    let y = y + dy as i32;
                    if self.monochrome {
                        writer.begin_row(y);
                        let (start, end) = writer.columns(self.x, self.width as i32);
                        for col in start.max(0)..end {
                            if row[col as usize / 8] & (0x80 >> (col & 7)) != 0 {
                                writer.pixel(self.x + col, 0, false);
                            }
                        }
                    } else {
                        writer.packed_row(self.x, y, self.width as i32, row);
                    }
                }
            }
        }
        super::preserve_polarity(
            target,
            self.x,
            self.y,
            self.width as i32,
            self.bottom - self.y,
        );
    }
}

struct MonoReceipt {
    dither: bool,
    hash: u32,
}

impl MonoReceipt {
    fn include(&mut self, bytes: &[u8]) {
        for &byte in bytes {
            self.hash = (self.hash ^ u32::from(byte)).wrapping_mul(16_777_619);
        }
    }
    fn dimensions(&mut self, width: usize, bottom: i32, stride: usize) {
        for value in [width as u32, bottom as u32, stride as u32] {
            self.hash = (self.hash ^ value).wrapping_mul(16_777_619);
        }
    }

    // Validate the original two-bit cache while preparing the immutable monochrome image.
    #[inline(never)]
    fn read_rows(
        &mut self,
        io: &mut Physical<'_>,
        dest: &mut [u8],
        x: i32,
        first: i32,
        width: usize,
    ) -> Result<(), LoadError> {
        let mut row = [0; MAX_ROW_BYTES];
        let source = &mut row[..width.div_ceil(4)];
        for (index, output) in dest.chunks_exact_mut(width.div_ceil(8)).enumerate() {
            if io.read(source) != source.len() {
                return Err(LoadError::Unavailable);
            }
            self.pack(source, output, x, first + index as i32, width);
        }
        Ok(())
    }

    fn pack(&mut self, source: &[u8], output: &mut [u8], x: i32, y: i32, width: usize) {
        self.include(source);
        xp_core::image::span::pack_monochrome(source, output, x, y, width, self.dither);
    }
}
