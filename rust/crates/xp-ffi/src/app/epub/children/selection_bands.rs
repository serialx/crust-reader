#![forbid(unsafe_code)]
//! A word selector builds its absolute page and selection before a FAST refresh.
use xp_ui::scene::Rect;

#[repr(C)]
pub struct SelectionPage {
    pub(super) bytes: *const u8,
    pub(super) len: usize,
    pub(super) font: i32,
    pub(super) x: i32,
    pub(super) y: i32,
    pub(super) clip: Rect,
}

pub(super) fn physical_clip(clip: Rect, orientation: u8) -> Option<[usize; 4]> {
    let panel_geometry = crate::app::epub::band_geometry::BandGeometry::current();
    let (x, y, w, h) = (
        usize::try_from(clip.x).ok()?,
        usize::try_from(clip.y).ok()?,
        usize::try_from(clip.w).ok()?,
        usize::try_from(clip.h).ok()?,
    );
    let (width, height) = if orientation & 1 == 0 {
        (panel_geometry.height, panel_geometry.width)
    } else {
        (panel_geometry.width, panel_geometry.height)
    };
    if x + w > width || y + h > height {
        return None;
    }
    Some(match orientation {
        0 => [
            y,
            panel_geometry.height - x - w,
            y + h,
            panel_geometry.height - x,
        ],
        1 => [
            panel_geometry.width - x - w,
            panel_geometry.height - y - h,
            panel_geometry.width - x,
            panel_geometry.height - y,
        ],
        2 => [
            panel_geometry.width - y - h,
            x,
            panel_geometry.width - y,
            x + w,
        ],
        3 => [x, y, x + w, y + h],
        _ => return None,
    })
}
