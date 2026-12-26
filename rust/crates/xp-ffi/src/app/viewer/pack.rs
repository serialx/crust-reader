#![forbid(unsafe_code)]
//! Turn an open BMP into a page: same size, or scaled down to the screen.
extern crate alloc;
use super::{
    page::{screen, Area, Packing, Page},
    sleep_art::{bmp::Placed, Bitmap, Filter, Header, Paint, Reason, Refused, Scratch, Screen},
};
use crate::bitmap::{Hal, Reader};
use alloc::{boxed::Box, vec::Vec};
use xp_core::{glyph::GlyphTarget, image::bmp};

/// The BMP reader with its file. `next` keeps the error of the last row.
pub(super) trait Source: Bitmap {
    fn dither(&mut self, on: bool) -> bool;
    fn shortage(&self) -> bool;
}

/// `dither` turns dithering on for this read only.
/// An error is true if memory was short.
pub(super) fn pack(
    source: &mut impl Source,
    target: &GlyphTarget,
    absolute: bool,
    dither: bool,
    inverted: bool,
    scratch: &mut impl Scratch,
) -> Result<Box<Page>, bool> {
    if dither && !source.dither(true) {
        return Err(true);
    }
    let result = read(source, target, absolute, inverted, scratch);
    if dither {
        source.dither(false);
    }
    result
}

fn read(
    source: &mut impl Source,
    target: &GlyphTarget,
    absolute: bool,
    inverted: bool,
    scratch: &mut impl Scratch,
) -> Result<Box<Page>, bool> {
    let h = source.header();
    let (width, height) = screen(target);
    let screen = Screen {
        width,
        height,
        crop: false,
        filter: Filter::None,
    };
    let place = Placed::new(screen, h).map_err(|_| false)?;
    let area = Area {
        x: place.x,
        y: place.y,
        width: place.width,
        height: place.height,
    };
    let scaled = place.mapped(h);
    let packing = if scaled && h.gray && !inverted {
        Packing::Scaled
    } else {
        Packing::Levels
    };
    let mut page = Page::new(target, area, h.gray, absolute, packing).ok_or(true)?;
    if scaled {
        // Later white samples overwrite gray ink. The inverted viewer collects ink only.
        let white = h.gray && !inverted;
        let mut refused = Refusal(scratch, false);
        let done = page.pixels(|page| {
            place.read(
                source,
                None,
                &mut 0,
                white,
                &mut refused,
                |x, y, level, _| {
                    page.set(x, y, level);
                    Ok(())
                },
            )
        });
        done.map_err(|_| refused.1 || source.shortage())?;
    } else {
        let mut file: Vec<u8> = scratch
            .admit(h.row_bytes)
            .ok()
            .and_then(|()| bmp::zeros(h.row_bytes))
            .ok_or(true)?;
        page.rows(h.top_down, |row| source.next(row, &mut file))
            .map_err(|_| source.shortage())?;
    }
    if inverted {
        page.flatten_inverted();
    }
    Ok(page)
}

/// Notes that the row buffer itself was refused.
struct Refusal<'a, S>(&'a mut S, bool);
impl<S: Scratch> Scratch for Refusal<'_, S> {
    fn admit(&mut self, len: usize) -> Paint {
        self.0.admit(len)
    }
    fn because(&mut self, _: Reason) {
        self.1 = true;
    }
}

/// An open BMP and its file.
pub(super) struct Open<'a> {
    pub reader: &'a mut Reader,
    pub file: Hal,
    pub shortage: bool,
}
impl Bitmap for Open<'_> {
    fn header(&self) -> Header {
        let r = &self.reader;
        Header {
            width: r.width,
            height: r.height,
            bpp: r.bpp,
            top_down: r.top_down,
            row_bytes: r.file_bytes(),
            gray: r.gray(),
        }
    }
    fn seek_undithered(&mut self, _: i32) -> Paint {
        // The viewer reads every row in order.
        Err(Refused)
    }
    fn next(&mut self, packed: &mut [u8], row: &mut [u8]) -> Paint {
        self.reader
            .next_row(&mut self.file, packed, row)
            .map_err(|e| {
                self.shortage = e.is_memory();
                Refused
            })
    }
}
impl Source for Open<'_> {
    fn dither(&mut self, on: bool) -> bool {
        self.reader.set_dithering(&mut self.file, on).is_ok()
    }
    fn shortage(&self) -> bool {
        self.shortage
    }
}
pub(super) struct Heap;
impl Scratch for Heap {
    fn admit(&mut self, _: usize) -> Paint {
        Ok(())
    }
}
