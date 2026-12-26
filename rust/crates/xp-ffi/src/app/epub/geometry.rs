#![forbid(unsafe_code)]
//! Convert the four physical toolbar insets to the usable rectangle.
use xp_ui::scene::Rect;

// The native sampler stores left, top, right, bottom in the four rect fields.
pub(super) fn toolbar_bounds(screen: Rect, insets: Rect) -> Rect {
    Rect {
        x: insets.x,
        y: insets.y,
        w: screen.w.wrapping_sub(insets.x).wrapping_sub(insets.w),
        h: screen.h.wrapping_sub(insets.y).wrapping_sub(insets.h),
    }
}
