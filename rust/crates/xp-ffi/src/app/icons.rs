//! Reader and Settings masks use a local clip, leaving the renderer's clip untouched.
use core::ffi::c_void;
use xp_core::glyph::{Clip, GlyphTarget, Surface};
use xp_ui::{reader_chrome::toolbar, scene::Rect};

#[repr(C)]
struct Icons {
    bookmark32: *const u8,
    trash24: *const u8,
    toolbar24: [*const u8; 5],
    settings32: [*const u8; 6],
    key_delete28: unsafe extern "C" fn() -> *const u8,
    current_plan: unsafe extern "C" fn() -> *mut c_void,
}
#[derive(Clone, Copy)]
enum Family {
    Reader,
    Settings,
}

extern "C" {
    static XP_READER_ICONS: Icons;
}

#[cfg(not(feature = "app-test"))]
#[inline(always)]
pub(super) unsafe fn draw(id: u32, rect: Rect, clip: Rect, paint: u8) {
    current(Family::Reader, id, rect, clip, paint);
}

pub(super) unsafe fn settings(id: u8, rect: Rect, clip: Rect, paint: u8) {
    current(Family::Settings, u32::from(id), rect, clip, paint);
}

#[inline(never)]
unsafe fn current(family: Family, id: u32, rect: Rect, clip: Rect, paint: u8) {
    let mut target = core::mem::MaybeUninit::uninit();
    crate::page_render::direct::xp_native_render_target(target.as_mut_ptr(), core::ptr::null_mut());
    compose(
        &XP_READER_ICONS,
        &mut target.assume_init_mut().glyphs,
        family,
        id,
        rect,
        clip,
        paint,
        (XP_READER_ICONS.current_plan)(),
    );
}

#[cfg(feature = "app-test")]
#[no_mangle]
unsafe extern "C" fn xp_test_icon(
    icons: &Icons,
    g: &GlyphTarget,
    plan: *mut c_void,
    settings: bool,
    id: u32,
    rect: Rect,
    clip: Rect,
    paint: u8,
) {
    let family = if settings {
        Family::Settings
    } else {
        Family::Reader
    };
    compose(
        icons,
        &mut core::ptr::read(g),
        family,
        id,
        rect,
        clip,
        paint,
        plan,
    );
}

// The render lock lends the active plan or the writable band/buffer for this call.
unsafe fn compose(
    icons: &Icons,
    g: &mut GlyphTarget,
    family: Family,
    id: u32,
    rect: Rect,
    clip: Rect,
    paint: u8,
    plan: *mut c_void,
) {
    use Family::{Reader, Settings};
    let (bits, size, toolbar) = match (family, id) {
        (Settings, 1..=6) => (icons.settings32[(id - 1) as usize], 32, false),
        (Reader, 0) => (icons.bookmark32, 32u16, false),
        (Reader, 1) => (icons.trash24, 24, false),
        (Reader, 3) => ((icons.key_delete28)(), 28, false),
        (Reader, toolbar::CONTENTS..=toolbar::NEXT) => {
            (icons.toolbar24[(id - toolbar::CONTENTS) as usize], 24, true)
        }
        _ => return,
    };
    if rect.w <= 0 || rect.h <= 0 {
        return;
    }
    let black = toolbar || paint != 1;
    let left = i32::from(clip.x);
    let top = i32::from(clip.y);
    g.clip = Clip {
        left,
        top,
        right: left + i32::from(clip.w),
        bottom: top + i32::from(clip.h),
    };
    // GfxRenderer::drawPixel writes the bit directly even in a gray pass.
    g.plane = 0;
    #[cfg(feature = "display-uc8253")]
    // Settings and toolbar masks are borrowed flash images. Reader list
    // masks retain their per-pixel shape records.
    if !plan.is_null() && (toolbar || matches!(family, Settings)) {
        use crate::ui_plan::{xp_ui_plan_image, Image};
        let image = Image {
            bits,
            rect,
            width: size,
            height: size,
            mode: if toolbar { 0 } else { 2 }, // Center or Contain
            rotation: 0,
            flags: 1 | (u8::from(!black) << 1),
        };
        xp_ui_plan_image(&mut *plan.cast(), &image, g.clip, g.orientation, true);
        return;
    }
    let mut surface = if plan.is_null() {
        if g.buffer.is_null() || !g.valid() || (cfg!(feature = "band-only") && g.strip == 0) {
            return;
        }
        Some(Surface::from_validated(
            g,
            core::slice::from_raw_parts_mut(g.buffer, g.buffer_len as usize),
        ))
    } else {
        None
    };
    // Center toolbar icons at native size. Lists use the SDK's 8.8 Contain scale.
    let side = i32::from(size);
    let w = i32::from(rect.w);
    let h = i32::from(rect.h);
    let dst = if toolbar {
        side
    } else {
        ((w.min(h) * 256 / side) * side) >> 8
    };
    let x0 = i32::from(rect.x) + (w - dst) / 2;
    let y0 = i32::from(rect.y) + (h - dst) / 2;
    let x1 = x0.max(g.clip.left).max(i32::from(rect.x));
    let x2 = (x0 + dst).min(g.clip.right).min(i32::from(rect.x) + w);
    let y1 = y0.max(g.clip.top).max(i32::from(rect.y));
    let y2 = (y0 + dst).min(g.clip.bottom).min(i32::from(rect.y) + h);
    for y in y1..y2 {
        let row = bits.add((((y - y0) * side / dst) * ((side + 7) / 8)) as usize);
        for x in x1..x2 {
            let sx = (x - x0) * side / dst;
            if *row.add(sx as usize / 8) & (128 >> (sx & 7)) != 0 {
                continue;
            }
            if let Some(s) = &mut surface {
                s.pixel(x, y, black);
            } else {
                // List masks consume one shape per ink pixel in the bounded plan.
                #[cfg(feature = "display-uc8253")]
                {
                    use xp_ui::scene::{Command, Kind};
                    let cmd = Command {
                        kind: Kind::Fill as u8,
                        rect: Rect {
                            x: x as i16,
                            y: y as i16,
                            w: 1,
                            h: 1,
                        },
                        paint: u8::from(!black),
                        corners: 15,
                        ..Command::default()
                    };
                    crate::ui_plan::xp_ui_plan_shape(
                        &mut *plan.cast(),
                        &cmd,
                        g.clip,
                        g.orientation,
                    );
                }
            }
        }
    }
}
