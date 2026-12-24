//! A QR code as one packed bitmap in a recorded picture.
use super::{abi, resources::Buffer};
use crate::ui_plan::{self, Image, Plan};
use core::ffi::c_void;
use xp_core::{assets, glyph::Clip};
use xp_ui::scene::Rect;

/// The native encoder: payload, version and the bitmap it fills. It reports its own failure.
pub(super) type Encode = unsafe extern "C" fn(abi::Text, u8, *mut u8, usize) -> bool;

/// Encode `text` and copy its modules into the plan. The bitmap is gone on return.
#[inline(never)]
pub(super) unsafe fn record(
    services: &'static abi::Resources,
    encode: Encode,
    plan: *mut c_void,
    bounds: Rect,
    clip: Rect,
    text: &[u8],
) -> bool {
    const FILL: u8 = 1;
    const PACKED: u8 = 8;
    let (payload, version, bytes) = assets::qr_bitmap_plan(text);
    let Some(bits) = Buffer::allocate(services, abi::MEMORY_DEFAULT, bytes) else {
        return false;
    };
    if !encode(
        abi::Text::from_bytes(payload),
        version,
        bits.as_ptr(),
        bytes,
    ) {
        return false;
    }
    let modules = version * 4 + 17;
    let area = [bounds.x, bounds.y, bounds.w, bounds.h].map(i32::from);
    let Some((x, y, px)) = assets::qr_origin(modules.into(), area) else {
        return false;
    };
    let side = (px * i32::from(modules)) as i16;
    let image = Image {
        bits: bits.as_ptr(),
        rect: Rect {
            x: x as i16,
            y: y as i16,
            w: side,
            h: side,
        },
        width: modules.into(),
        height: modules.into(),
        mode: FILL,
        rotation: 0,
        flags: PACKED,
    };
    let clip = Clip {
        left: clip.x.into(),
        top: clip.y.into(),
        right: i32::from(clip.x) + i32::from(clip.w),
        bottom: i32::from(clip.y) + i32::from(clip.h),
    };
    let plan = &mut *plan.cast::<Plan>();
    let orientation = super::scene::list::target().glyphs.orientation;
    ui_plan::xp_ui_plan_image(plan, &image, clip, orientation, false);
    ui_plan::xp_ui_plan_ready(plan)
}
