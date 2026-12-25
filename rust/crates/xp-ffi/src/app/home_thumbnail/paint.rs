//! Immediate Home and grid covers, including draws into a recording renderer.
use super::{origin, Bitmap, BitmapInfo, Consume, Rect, Source};
use crate::page_render::direct::{xp_native_render_target, Target};
use core::{ffi::c_void, ptr, slice};
use xp_core::strip::Strip;

impl Bitmap {
    #[inline(never)]
    pub(in crate::app) fn draw(&mut self, slot: Rect, shift: i32) -> bool {
        let info = self.info();
        if info.valid == 0 || slot.w <= 0 || slot.h <= 0 {
            return false;
        }
        // The render lock lends the active buffer or plan until the last row returns.
        unsafe {
            let mut target = core::mem::MaybeUninit::uninit();
            let cache = xp_native_render_target(target.as_mut_ptr()) != 0;
            let target = target.assume_init_mut();
            if cache && !target.fonts.is_null() && crate::font_runtime::scanning(target.fonts) != 0
            {
                return false;
            }
            paint(
                self,
                info,
                slot,
                shift,
                target,
                crate::app::icons::current_plan(),
            )
        }
    }
}

struct Rows<'a> {
    source: &'a mut dyn Source,
    x: i32,
    y: i32,
    width: u16,
    screen_height: i32,
}

impl Rows<'_> {
    fn read(&mut self, consume: Consume) -> bool {
        self.source.rows(self.y, self.screen_height, consume)
    }
}

unsafe fn paint(
    source: &mut dyn Source,
    info: BitmapInfo,
    slot: Rect,
    shift: i32,
    target: &mut Target,
    _plan: *mut c_void,
) -> bool {
    let g = &mut target.glyphs;
    let (sw, sh) = if g.orientation & 1 == 0 {
        (g.height, g.width)
    } else {
        (g.width, g.height)
    };
    let (x, y) = origin(info, slot, shift);
    let mut rows = Rows {
        source,
        x,
        y,
        width: info.width as u16,
        screen_height: sh,
    };
    // Shift the art only. The slot and the enclosing clip stay fixed.
    g.clip.left = g.clip.left.max(i32::from(slot.x)).max(x).max(0);
    g.clip.top = g.clip.top.max(i32::from(slot.y)).max(y).max(0);
    g.clip.right = g
        .clip
        .right
        .min(i32::from(slot.x) + i32::from(slot.w))
        .min(x + info.width)
        .min(sw);
    g.clip.bottom = g
        .clip
        .bottom
        .min(i32::from(slot.y) + i32::from(slot.h))
        .min(y + info.height)
        .min(sh);
    let plane = g.plane;
    if info.one_bit != 0 {
        g.plane = 0;
    }
    #[cfg(feature = "display-uc8253")]
    if let Some(plan) = _plan.cast::<crate::ui_plan::Plan>().as_mut() {
        let ok = stage(&mut rows, g, plan, info.row_bytes);
        if !ok {
            plan.refuse();
        }
        return ok;
    }
    if g.buffer.is_null() || !g.valid() || (cfg!(feature = "band-only") && g.strip == 0) {
        return false;
    }
    let bytes = slice::from_raw_parts_mut(g.buffer, g.buffer_len as usize);
    let Some(mut strip) = Strip::new(ptr::read(g), bytes) else {
        return false;
    };
    let width = rows.width;
    if !rows.read(&mut |y, packed| {
        strip.packed_row(x, y, width, packed);
    }) {
        return false;
    }
    g.plane = plane;
    // Counter-inversion belongs to framebuffer images and opt-in reader strips.
    if !cfg!(feature = "band-only") && (g.strip == 0 || cfg!(feature = "reader-strips")) {
        crate::page_render::images::preserve_polarity(target, x, y, info.width, info.height);
    }
    true
}

#[cfg(feature = "display-uc8253")]
struct Masks<'a> {
    black: *mut u8,
    white: *mut u8,
    target: &'a xp_core::glyph::GlyphTarget,
    x: i32,
}

#[cfg(feature = "display-uc8253")]
unsafe fn stage(
    rows: &mut Rows,
    g: &xp_core::glyph::GlyphTarget,
    plan: &mut crate::ui_plan::Plan,
    row_bytes: u16,
) -> bool {
    use crate::ui_plan::{xp_ui_plan_stage_mask, xp_ui_plan_workspace};
    let c = g.clip;
    let mut masks = Masks {
        black: ptr::null_mut(),
        white: ptr::null_mut(),
        target: g,
        x: rows.x,
    };
    if c.left < c.right && c.top < c.bottom {
        let rect = Rect {
            x: c.left as i16,
            y: c.top as i16,
            w: (c.right - c.left) as i16,
            h: (c.bottom - c.top) as i16,
        };
        masks.black = xp_ui_plan_stage_mask(plan, rect, g.orientation, false);
        if masks.black.is_null() {
            return false;
        }
        if g.plane != 0 {
            masks.white = xp_ui_plan_stage_mask(plan, rect, g.orientation, true);
            if masks.white.is_null() {
                return false;
            }
        }
    }
    // Even a fully clipped recording checked scratch and consumed the file.
    let scratch = usize::from(rows.width).div_ceil(4) + usize::from(row_bytes);
    xp_ui_plan_workspace(plan, scratch + 8) && rows.read(&mut |y, packed| masks.row(y, packed))
}

#[cfg(feature = "display-uc8253")]
impl Masks<'_> {
    /// The plan keeps both masks for the clip of `target` while its workspace is lent.
    fn row(&self, y: i32, packed: &[u8]) {
        let d = self;
        let g = d.target;
        let c = g.clip;
        if d.black.is_null() || !(c.top..c.bottom).contains(&y) {
            return;
        }
        let stride = ((c.right - c.left) as usize).div_ceil(8);
        let start = (y - c.top) as usize * stride;
        for x in c.left..c.right {
            let sx = (x - d.x) as usize;
            let level = (packed[sx / 4] >> (6 - 2 * (sx % 4))) & 3;
            let mask = match g.plane {
                0 if level < 3 => d.black,
                0 => continue,
                _ if g.absolute != 0 && level != 3 && level != g.plane => d.black,
                _ if g.absolute != 0 || level == 1 || (g.plane == 2 && level == 2) => d.white,
                _ => continue,
            };
            let dx = (x - c.left) as usize;
            unsafe { *mask.add(start + dx / 8) |= 0x80 >> (dx % 8) };
        }
    }
}

#[cfg(feature = "app-test")]
mod test_support {
    use super::*;

    extern "C" {
        fn xp_test_thumbnail_rows(
            bitmap: *mut c_void,
            top: i32,
            screen_height: i32,
            context: *mut c_void,
            row: unsafe extern "C" fn(*mut c_void, i32, *const u8),
        ) -> bool;
    }
    struct Fixture(*mut c_void, usize);
    struct Sink<'a, 'b>(&'a mut Consume<'b>, usize);
    unsafe extern "C" fn row(context: *mut c_void, y: i32, packed: *const u8) {
        let sink = &mut *context.cast::<Sink>();
        (sink.0)(y, slice::from_raw_parts(packed, sink.1));
    }
    impl Source for Fixture {
        fn rows(&mut self, top: i32, screen_height: i32, mut consume: Consume) -> bool {
            let mut sink = Sink(&mut consume, self.1);
            unsafe {
                xp_test_thumbnail_rows(
                    self.0,
                    top,
                    screen_height,
                    ptr::from_mut(&mut sink).cast(),
                    row,
                )
            }
        }
    }
    #[no_mangle]
    unsafe extern "C" fn xp_app_test_thumbnail(
        bitmap: *mut c_void,
        info: BitmapInfo,
        slot: Rect,
        shift: i32,
        target: &Target,
        plan: *mut c_void,
    ) -> bool {
        let mut source = Fixture(bitmap, (info.width as usize).div_ceil(4));
        paint(&mut source, info, slot, shift, &mut ptr::read(target), plan)
    }
}
