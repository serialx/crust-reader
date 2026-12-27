//! Home thumbnails take packed rows from the BMP reader one at a time.
#[cfg(not(test))]
mod paint;
#[cfg(test)]
impl Bitmap {
    pub(super) fn draw(&mut self, _: Rect, _: i32) -> bool {
        panic!("owner fixture must use its scene observer")
    }
}
extern crate alloc;
#[cfg(test)]
use alloc::vec::Vec;
#[cfg(test)]
use core::ffi::c_void;
#[cfg(test)]
use xp_core::glyph::{GlyphTarget, Surface};
use xp_ui::scene::Rect;

use super::{abi::BitmapInfo, resources::Text};
#[cfg(test)]
type RowSink = unsafe extern "C" fn(*mut c_void, i32, *const u8);
/// Screen line and packed two-bit pixels of one picture row.
type Consume<'a> = &'a mut dyn FnMut(i32, &[u8]);

/// A cover file and its reader in one block.
pub struct Bitmap {
    owner: alloc::vec::Vec<crate::bitmap::OpenBitmap>,
    parsed: bool,
}

impl Bitmap {
    pub fn open(path: &Text) -> Option<Self> {
        let name = if path.is_empty() {
            c"".as_ptr().cast()
        } else {
            path.wire().data // Text keeps a NUL after its bytes.
        };
        let mut owner = alloc::vec::Vec::new();
        owner.try_reserve_exact(1).ok()?;
        // The block is reserved; it counts as filled only when the file is open.
        unsafe {
            if !crate::bitmap::OpenBitmap::open(owner.as_mut_ptr(), c"HOME", name, false, None) {
                return None;
            }
            owner.set_len(1);
        }
        let parsed = owner[0].parse().is_ok();
        Some(Self { owner, parsed })
    }

    pub fn info(&self) -> BitmapInfo {
        let reader = &self.owner[0].reader;
        BitmapInfo {
            width: reader.width,
            height: reader.height,
            valid: self.parsed.into(),
            one_bit: reader.one_bit().into(),
            row_bytes: reader.file_bytes() as u16,
        }
    }

    pub(super) fn file(&mut self) -> &mut crate::bitmap::OpenBitmap {
        &mut self.owner[0]
    }
}

trait Source {
    fn rows(&mut self, top: i32, screen_height: i32, consume: Consume) -> bool;
}

impl Source for Bitmap {
    fn rows(&mut self, top: i32, screen_height: i32, consume: Consume) -> bool {
        let (reader, mut file) = self.file().split();
        let (packed, bytes) = (reader.packed_bytes(), reader.file_bytes());
        let Some(mut row) = xp_core::image::bmp::zeros(packed + bytes) else {
            return false;
        };
        let (packed, bytes) = row.split_at_mut(packed);
        for i in 0..reader.height {
            let line = if reader.top_down {
                i
            } else {
                reader.height - 1 - i
            };
            let y = top + line;
            let below = y >= screen_height;
            // A one-bit cover is always read to its end.
            if below && reader.top_down && !reader.one_bit() {
                break;
            }
            if reader.next_row(&mut file, packed, bytes).is_err() {
                return false;
            }
            if !below || reader.one_bit() {
                consume(y, packed);
            }
        }
        true
    }
}

#[cfg(test)]
pub(super) struct Thumbnail {
    left: i32,
    top: i32,
    width: usize,
    stride: usize,
    ink: Vec<u8>,
}

#[cfg(test)]
struct Decode<'a> {
    ink: &'a mut [u8],
    top: i32,
    width: usize,
    stride: usize,
    source_x: usize,
    source_width: usize,
}

struct Crop {
    left: i32,
    top: i32,
    width: usize,
    stride: usize,
    size: usize,
    y: i32,
    source_x: usize,
}
fn origin(info: BitmapInfo, slot: Rect, shift: i32) -> (i32, i32) {
    let x = i32::from(slot.x) + (i32::from(slot.w) - info.width) / 2 + shift;
    let y = i32::from(slot.y) + (i32::from(slot.h) - info.height) / 2;
    (x, y)
}

impl Crop {
    fn new(info: BitmapInfo, slot: Rect, screen: Rect, clip: Rect) -> Option<Self> {
        if info.valid == 0 || info.width <= 0 || info.height <= 0 {
            return None;
        }
        let (x, y) = origin(info, slot, 0);
        let left = x.max(i32::from(slot.x)).max(i32::from(clip.x)).max(0);
        let top = y.max(i32::from(slot.y)).max(i32::from(clip.y)).max(0);
        let right = (x + info.width)
            .min(i32::from(slot.x) + i32::from(slot.w))
            .min(i32::from(clip.x) + i32::from(clip.w))
            .min(screen.w.into());
        let bottom = (y + info.height)
            .min(i32::from(slot.y) + i32::from(slot.h))
            .min(i32::from(clip.y) + i32::from(clip.h))
            .min(screen.h.into());
        let width = (right - left).max(0) as usize;
        let height = (bottom - top).max(0) as usize;
        let stride = width.div_ceil(8);
        let size = stride.checked_mul(height)?;
        Some(Self {
            left,
            top,
            width,
            stride,
            size,
            y,
            source_x: (left - x) as usize,
        })
    }
}

pub(super) fn mask_bytes(
    info: xp_ui::home::view::Cover,
    slot: Rect,
    screen: Rect,
    orientation: u8,
) -> usize {
    let Some(c) = Crop::new(
        BitmapInfo {
            width: info.width,
            height: info.height,
            valid: u8::from(info.status == 2),
            one_bit: 0,
            row_bytes: 0,
        },
        slot,
        screen,
        screen,
    ) else {
        return 0;
    };
    if c.size == 0 {
        return 0;
    }
    let h = c.size / c.stride;
    let (x, width, rows) = match orientation {
        0 => (c.top, h, c.width),
        1 => (i32::from(screen.w) - c.left - c.width as i32, c.width, h),
        2 => (i32::from(screen.h) - c.top - h as i32, h, c.width),
        _ => (c.left, c.width, h),
    };
    (width + (x & 7) as usize).div_ceil(8) * rows
}

#[cfg(feature = "display-uc8253")]
pub(super) unsafe fn record(
    plan: &mut crate::ui_plan::Plan,
    bitmap: &mut Bitmap,
    slot: Rect,
    screen: Rect,
    clip: Rect,
    (orientation, inverted): (u8, bool),
    save: impl FnOnce(Rect, &[u8]),
) -> bool {
    let info = bitmap.info();
    let Some(c) = Crop::new(info, slot, screen, clip) else {
        return false;
    };
    if c.size == 0 {
        return true;
    }
    let rect = Rect {
        x: c.left as i16,
        y: c.top as i16,
        w: c.width as i16,
        h: (c.size / c.stride) as i16,
    };
    let mut native = plan.native(rect, orientation);
    let prefix = native.x & 7;
    native.x -= prefix;
    native.w += prefix;
    let bits = crate::ui_plan::xp_ui_plan_stage_mask(plan, native, 3, false);
    if bits.is_null() {
        return false;
    }
    // The widest accepted BMP row is BGRA32, plus the packed two-bit row.
    let width = info.width as usize;
    if !crate::ui_plan::xp_ui_plan_workspace(
        plan,
        width
            .saturating_mul(4)
            .saturating_add(width.div_ceil(4))
            .saturating_add(8),
    ) {
        return false;
    }
    let stride = (native.w as usize).div_ceil(8);
    let mut decode = CoverRows {
        ink: core::slice::from_raw_parts_mut(bits, stride * native.h as usize),
        crop: c,
        stride: (stride * 8) as i32,
        prefix: i32::from(prefix),
        orientation,
        inverted,
    };
    let ok = bitmap.rows(decode.crop.y, i32::from(screen.h), &mut |y, packed| {
        decode.row(y, packed)
    });
    if ok {
        save(native, decode.ink);
    }
    ok
}

#[cfg(feature = "display-uc8253")]
struct CoverRows<'a> {
    ink: &'a mut [u8],
    crop: Crop,
    stride: i32,
    prefix: i32,
    orientation: u8,
    inverted: bool,
}

#[cfg(feature = "display-uc8253")]
impl CoverRows<'_> {
    fn row(&mut self, y: i32, row: &[u8]) {
        let d = self;
        let w = d.crop.width as i32;
        let h = (d.crop.size / d.crop.stride) as i32;
        let y = y - d.crop.top;
        if !(0..h).contains(&y) {
            return;
        }
        // Walk one logical BMP row in the final native mask. Stride is in bits.
        let (start, step) = match d.orientation {
            0 => ((w - 1) * d.stride + y, -d.stride),
            1 => ((h - 1 - y) * d.stride + w - 1, -1),
            2 => (h - 1 - y, d.stride),
            _ => (y * d.stride, 1),
        };
        let mut bit = start + d.prefix;
        for sx in d.crop.source_x..d.crop.source_x + d.crop.width {
            // Home paints on white before the border and corner masks. Counter
            // the panel inversion only inside the crop, never in byte padding.
            let white = (row[sx / 4] >> (6 - 2 * (sx % 4))) & 3 == 3;
            if white == d.inverted {
                d.ink[bit as usize / 8] |= 0x80 >> (bit & 7);
            }
            bit += step;
        }
    }
}

#[cfg(test)]
impl Thumbnail {
    fn decode(
        info: BitmapInfo,
        slot: Rect,
        screen: Rect,
        rows: impl FnOnce(i32, *mut c_void, RowSink) -> bool,
    ) -> Option<Self> {
        let crop = Crop::new(info, slot, screen, screen)?;
        let Crop {
            left,
            top,
            width,
            stride,
            size,
            y,
            source_x,
        } = crop;
        let mut ink = Vec::new();
        ink.try_reserve_exact(size).ok()?;
        ink.resize(size, 0);
        let mut thumb = Self {
            left,
            top,
            width,
            stride,
            ink,
        };
        if size != 0 {
            let mut decode = Decode {
                ink: &mut thumb.ink,
                top,
                width,
                stride,
                source_x,
                source_width: info.width as usize,
            };
            if !rows(y, (&mut decode as *mut Decode).cast(), decode_row) {
                return None;
            }
        }
        Some(thumb)
    }

    pub unsafe fn paint(&self, target: &GlyphTarget) {
        if self.stride == 0 || self.ink.is_empty() {
            return;
        }
        let bytes =
            unsafe { core::slice::from_raw_parts_mut(target.buffer, target.buffer_len as usize) };
        let Some(mut surface) = Surface::new(target, bytes) else {
            return;
        };
        for (row, data) in self.ink.chunks_exact(self.stride).enumerate() {
            let y = self.top + row as i32;
            if !target.intersects_strip(self.left, y, self.left + self.width as i32 - 1, y) {
                continue;
            }
            for (i, &byte) in data.iter().enumerate() {
                let mut bits = byte;
                while bits != 0 {
                    let offset = bits.leading_zeros();
                    surface.pixel(self.left + (8 * i) as i32 + offset as i32, y, true);
                    bits &= !(0x80 >> offset);
                }
            }
        }
    }
}

#[cfg(test)]
unsafe extern "C" fn decode_row(context: *mut c_void, y: i32, packed: *const u8) {
    let decode = unsafe { &mut *context.cast::<Decode>() };
    let Ok(index) = usize::try_from(y - decode.top) else {
        return;
    };
    let Some(out) = decode.ink.chunks_exact_mut(decode.stride).nth(index) else {
        return;
    };
    let row = unsafe { core::slice::from_raw_parts(packed, decode.source_width.div_ceil(4)) };
    for dx in 0..decode.width {
        let sx = decode.source_x + dx;
        if (row[sx / 4] >> (6 - 2 * (sx % 4))) & 3 != 3 {
            out[dx / 8] |= 0x80 >> (dx % 8);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::home_test_allocator::Probe;
    use core::alloc::Layout;
    use xp_core::glyph::Clip;

    fn info() -> BitmapInfo {
        BitmapInfo {
            width: 31,
            height: 29,
            valid: 1,
            one_bit: 0,
            row_bytes: 8,
        }
    }
    fn shade(x: i32, y: i32) -> u8 {
        ((x * 3 + y / 2) % 4) as u8
    }
    fn decode(slot: Rect, screen: Rect) -> Option<Thumbnail> {
        Thumbnail::decode(info(), slot, screen, |top, ctx, row| {
            for y in (0..29).rev() {
                let mut bytes = [0u8; 8];
                for x in 0..31 {
                    bytes[x as usize / 4] |= shade(x, y) << (6 - 2 * (x % 4));
                }
                unsafe { row(ctx, top + y, bytes.as_ptr()) };
            }
            true
        })
    }
    #[test]
    fn cover_matches_full_clipped_bitmap_on_all_band_schedules() {
        let (w, h) = (48, 40);
        for orientation in 0..4 {
            let (sw, sh) = if orientation % 2 == 0 { (h, w) } else { (w, h) };
            let screen = Rect {
                x: 0,
                y: 0,
                w: sw,
                h: sh,
            };
            for slot in [
                Rect {
                    x: 3,
                    y: 5,
                    w: 19,
                    h: 13,
                },
                Rect {
                    x: -3,
                    y: -2,
                    w: 40,
                    h: 35,
                },
                Rect {
                    x: 34,
                    y: 32,
                    w: 22,
                    h: 21,
                },
            ] {
                let thumb = decode(slot, screen).unwrap();
                let x0 = i32::from(slot.x) + (i32::from(slot.w) - 31) / 2;
                let y0 = i32::from(slot.y) + (i32::from(slot.h) - 29) / 2;
                let mut expected = [0xb7; 240];
                for y in 0..29 {
                    for x in 0..31 {
                        let (lx, ly) = (x0 + x, y0 + y);
                        if !(0..i32::from(sw)).contains(&lx)
                            || !(0..i32::from(sh)).contains(&ly)
                            || !(i32::from(slot.x)..i32::from(slot.x + slot.w)).contains(&lx)
                            || !(i32::from(slot.y)..i32::from(slot.y + slot.h)).contains(&ly)
                            || shade(x, y) == 3
                        {
                            continue;
                        }
                        let (px, py) = match orientation {
                            0 => (ly, i32::from(h) - 1 - lx),
                            1 => (i32::from(w) - 1 - lx, i32::from(h) - 1 - ly),
                            2 => (i32::from(w) - 1 - ly, lx),
                            _ => (lx, ly),
                        };
                        expected[(py * 6 + px / 8) as usize] &= !(0x80 >> (px % 8));
                    }
                }
                for step in [1, 7, 16, 39, 40] {
                    for y in (0..u32::from(h as u16)).step_by(step).rev() {
                        let rows = step.min(h as usize - y as usize);
                        let mut bytes = vec![0xcf; (rows + 2) * 6];
                        bytes[6..6 + rows * 6].fill(0xb7);
                        let target = GlyphTarget {
                            buffer: bytes[6..].as_mut_ptr(),
                            buffer_len: (rows * 6) as u32,
                            width: w.into(),
                            height: h.into(),
                            stride: 6,
                            origin_y: y as i32,
                            rows: rows as i32,
                            clip: Clip {
                                left: 0,
                                top: 0,
                                right: sw.into(),
                                bottom: sh.into(),
                            },
                            orientation,
                            plane: 0,
                            absolute: 0,
                            strip: 1,
                            scanning: 0,
                        };
                        unsafe { thumb.paint(&target) };
                        assert_eq!(
                            &bytes[6..6 + rows * 6],
                            &expected[y as usize * 6..(y as usize + rows) * 6]
                        );
                        assert_eq!(&bytes[..6], &[0xcf; 6]);
                        assert_eq!(&bytes[6 + rows * 6..], &[0xcf; 6]);
                    }
                }
            }
        }
    }
    #[test]
    fn failed_cover_storage_and_card_read_release_the_partial_cover() {
        let rect = Rect {
            x: 0,
            y: 0,
            w: 15,
            h: 12,
        };
        let observer = Probe::new(Layout::array::<u8>(24).unwrap());
        observer.fail_next();
        assert!(Thumbnail::decode(info(), rect, rect, |_, _, _| panic!(
            "decoded after refusal"
        ))
        .is_none());
        assert_eq!(observer.counts(), (1, 0, 0, 0, 1));
        assert!(Thumbnail::decode(info(), rect, rect, |_, _, _| false).is_none());
        assert_eq!(observer.counts(), (2, 1, 1, 0, 1));
    }
}
