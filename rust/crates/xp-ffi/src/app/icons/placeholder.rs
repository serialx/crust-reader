use super::{mask, Mode, XP_READER_ICONS};
use core::ffi::c_void;
use xp_core::glyph::{GlyphTarget, Surface};
use xp_ui::scene::Rect;

// Rust-only owner tests observe scene publication and have no native renderer.
#[cfg(test)]
pub(in crate::app) fn placeholder(_: Rect) {
    panic!("owner fixture must use its scene observer");
}

#[cfg(not(test))]
pub(in crate::app) fn placeholder(rect: Rect) {
    unsafe { placeholder_on(rect, (XP_READER_ICONS.current_plan)()) }
}

// The renderer lends one locked strip or buffer. Recording takes precedence over scanning.
#[inline(never)]
pub(in crate::app) unsafe fn placeholder_on(rect: Rect, plan: *mut c_void) {
    unsafe {
        let mut target = core::mem::MaybeUninit::uninit();
        let cache = crate::page_render::direct::xp_native_render_target(
            target.as_mut_ptr(),
            core::ptr::null_mut(),
        ) != 0;
        let target = target.assume_init_mut();
        if plan.is_null() && cache && !target.fonts.is_null() {
            target.glyphs.scanning = crate::font_runtime::scanning(target.fonts);
        }
        paint_placeholder(&mut target.glyphs, rect, plan);
    }
}

#[cfg(feature = "app-test")]
#[no_mangle]
unsafe extern "C" fn xp_app_test_placeholder(g: &GlyphTarget, rect: Rect, plan: *mut c_void) {
    paint_placeholder(&mut core::ptr::read(g), rect, plan);
}

unsafe fn paint_placeholder(g: &mut GlyphTarget, rect: Rect, plan: *mut c_void) {
    if rect.w <= 0 || rect.h <= 0 {
        return;
    }
    let top = rect.h / 3;
    if plan.is_null() {
        if g.buffer.is_null() || !g.valid() || (cfg!(feature = "band-only") && g.strip == 0) {
            return;
        }
        let bytes = core::slice::from_raw_parts_mut(g.buffer, g.buffer_len as usize);
        let mut surface = Surface::from_validated(g, bytes);
        let (x, y, w, h) = (
            i32::from(rect.x),
            i32::from(rect.y),
            i32::from(rect.w),
            i32::from(rect.h),
        );
        surface.fill(x, y, w, h, false);
        surface.fill(x, y + i32::from(top), w, h - i32::from(top), true);
        surface.fill(x, y, w, 1, true);
        surface.fill(x + w - 1, y, 1, h, true);
        surface.fill(x, y + h - 1, w, 1, true);
        surface.fill(x, y, 1, h, true);
    } else {
        #[cfg(feature = "display-uc8253")]
        {
            use xp_ui::scene::{Command, Kind};
            let mut command = Command {
                kind: Kind::Fill as u8,
                rect,
                paint: 1,
                corners: 15,
                ..Command::default()
            };
            let record = |c: &Command| {
                crate::ui_plan::xp_ui_plan_shape(&mut *plan.cast(), c, g.clip, g.orientation)
            };
            record(&command);
            command.paint = 0;
            command.rect.h -= top;
            if let Some(y) = rect.y.checked_add(top) {
                command.rect.y = y;
            } else {
                command.kind = u8::MAX;
            }
            record(&command);
            command.rect = rect;
            command.kind = Kind::Stroke as u8;
            command.width = 1;
            record(&command);
        }
    }
    if rect.w >= 36 && top >= 36 {
        let icon = Rect {
            x: rect.x.wrapping_add(24.min((rect.w - 32) / 2)),
            y: rect.y.wrapping_add(24.min((top - 32) / 2)),
            w: 32,
            h: 32,
        };
        mask(
            g,
            XP_READER_ICONS.cover32,
            32,
            icon,
            true,
            Mode::Cover,
            plan,
        );
    }
}
