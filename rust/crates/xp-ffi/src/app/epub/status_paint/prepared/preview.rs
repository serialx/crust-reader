//! Settings uses the same prepared text and battery as a reading page, above its button hints.
#[cfg(not(crust_shipping))]
use super::*;
#[cfg(not(crust_shipping))]
use crate::app::stable_owner;
#[cfg(not(crust_shipping))]
use alloc::{boxed::Box, vec::Vec};

#[cfg(not(crust_shipping))]
struct Preview {
    status: Prepared,
    target: GlyphTarget,
    white: Vec<u8>,
    black: Vec<u8>,
}

#[cfg(not(crust_shipping))]
impl Preview {
    unsafe fn create(facts: &Facts, title: Text, native: &Target) -> Option<Box<Self>> {
        let width = usize::try_from(facts.screen_width).ok()?;
        let end = usize::try_from(facts.screen_height).ok()?;
        let top = (Layout::new(facts).text_y - 8).clamp(0, facts.screen_height) as usize;
        let rows = end - top;
        let stride = width / 8;
        let size = rows.checked_mul(stride)?;
        if size == 0 || size > 7920 || width % 8 != 0 {
            return None;
        }
        let mut white = Vec::new();
        let mut black = Vec::new();
        white.try_reserve_exact(size).ok()?;
        black.try_reserve_exact(size).ok()?;
        white.resize(size, 255);
        black.resize(size, 0);
        let glyphs = GlyphTarget {
            buffer: white.as_mut_ptr(),
            buffer_len: size as u32,
            width: width as i32,
            height: end as i32,
            stride: stride as i32,
            origin_y: top as i32,
            rows: rows as i32,
            clip: xp_core::glyph::Clip {
                left: 0,
                top: 0,
                right: width as i32,
                bottom: end as i32,
            },
            orientation: 3,
            plane: 0,
            absolute: 0,
            strip: 1,
            scanning: 0,
        };
        if !glyphs.valid() {
            return None;
        }
        let mut target = Target {
            glyphs,
            fonts: native.fonts,
            native: native.native,
            inverted: 0,
        };
        // The preview bar stops at the bezel. Its geometry is painted below.
        let mut prep = *facts;
        prep.bar_mode = 2;
        let value = XpEpubStatus {
            title,
            book_progress: 75.,
            page: 8,
            pages: 32,
            y_offset: 0,
            bookmarked: 0,
            building: 0,
        };
        let mut status = Prepared::new(&prep, &value, &mut target)?;
        if facts.bar_mode != 2 {
            white.fill(255);
            status.progress.paint(&target.glyphs);
            let width = facts.screen_width - facts.margin_left - facts.margin_right;
            let progress = if facts.bar_mode == 0 { 75 } else { 25 };
            let h = i32::from(facts.bar_height);
            shapes(&target.glyphs, |s| {
                s.fill(
                    facts.margin_left,
                    facts.screen_height - facts.margin_bottom - h,
                    width * progress / 100,
                    h,
                    true,
                )
            });
            status.progress = Ink::take(&target.glyphs)?;
        }
        stable_owner::allocate(|p: *mut Self| {
            p.write(Self {
                status,
                target: target.glyphs,
                white,
                black,
            })
        })
    }

    unsafe fn compose(&mut self, f: &Facts, layout_percent: u16) {
        for (bytes, background) in [(&mut self.white, 255), (&mut self.black, 0)] {
            bytes.fill(background);
            self.target.buffer = bytes.as_mut_ptr();
            self.status
                .paint_with_layout_percent(f, &self.target, layout_percent);
        }
    }
}

#[cfg(not(crust_shipping))]
#[no_mangle]
unsafe extern "C" fn xp_ui_status_preview(f: &Facts, title: Text, target: &Target) -> *mut Preview {
    Preview::create(f, title, target).map_or(ptr::null_mut(), Box::into_raw)
}
#[cfg(not(crust_shipping))]
#[no_mangle]
unsafe extern "C" fn xp_ui_status_preview_commit(p: &mut Preview, f: &Facts, layout_percent: u16) {
    p.compose(f, layout_percent)
}
#[cfg(not(crust_shipping))]
#[no_mangle]
unsafe extern "C" fn xp_ui_status_preview_paint(p: &Preview, target: &GlyphTarget) {
    let stride = p.target.stride as usize;
    shapes(target, |s| {
        for (i, (&white, &black)) in p.white.iter().zip(&p.black).enumerate() {
            let mut changed = !white | black;
            while changed != 0 {
                let bit = changed.leading_zeros() as i32;
                s.pixel(
                    (i % stride * 8) as i32 + bit,
                    p.target.origin_y + (i / stride) as i32,
                    white & (0x80 >> bit) == 0,
                );
                changed &= !(0x80 >> bit);
            }
        }
    });
}
#[cfg(not(crust_shipping))]
#[no_mangle]
unsafe extern "C" fn xp_ui_status_preview_drop(p: *mut Preview) {
    if !p.is_null() {
        drop(Box::from_raw(p));
    }
}
