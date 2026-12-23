//! Native page placements owned by a Text Settings or Details presentation.
use crate::ui_plan::Plan;
use xp_core::glyph::Clip;
use xp_ui::scene::Rect;

#[no_mangle]
pub unsafe extern "C" fn xp_ui_plan_page_source(
    plan: &mut Plan,
    data: *const u8,
    length: usize,
    font: i32,
    x: i32,
    y: i32,
    _bounds: Rect,
    clip: Clip,
    orientation: u8,
) -> bool {
    #[cfg(feature = "reader-strips")]
    return false;
    #[cfg(not(feature = "reader-strips"))]
    {
        use crate::page_render::{direct, gray, Recording};
        if data.is_null() || length > isize::MAX as usize {
            return false;
        }
        let Some(mut target) = gray::snapshot() else {
            return false;
        };
        target.glyphs.clip = clip;
        target.glyphs.orientation = orientation;
        let engine = xp_core::textm::native::Engine::new(
            crate::font_registry::xp_font_registry_provider(target.fonts.cast()),
        );
        direct::record(
            core::slice::from_raw_parts(data, length),
            &target,
            &engine,
            Recording::Preview(plan),
            font,
            x,
            y,
        ) == 0
            && crate::ui_plan::xp_ui_plan_ready(plan)
    }
}
