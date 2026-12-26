#![forbid(unsafe_code)]
//! The window covers the bar and its labels. Only OTA clears to the screen edge.
use super::{Rect, State, FONTS, OTA, SD};
#[cfg(not(feature = "band-only"))]
use super::{SceneView, CACHE};
#[cfg(not(feature = "band-only"))]
use xp_ui::scene::Refresh;

// Returned by value from the native renderer. No pointers into the canvas.
#[repr(C)]
#[derive(Default)]
pub struct Metrics {
    pub bar: Rect,
    pub line_height: i32,
    pub spacing: i32,
    pub width: i16,
    pub height: i16,
    pub kind: u8,
    pub found: bool,
    pub a4: bool,
}

const _: () = assert!(core::mem::size_of::<Metrics>() == 24);

impl Metrics {
    pub fn region(&self) -> Rect {
        if !self.found {
            return Rect::default();
        }
        let height = match self.kind {
            OTA => i32::from(self.height) - i32::from(self.bar.y),
            FONTS => i32::from(self.bar.h) + self.line_height + 15,
            _ => i32::from(self.bar.h) + self.line_height + 2 * self.spacing,
        };
        Rect {
            x: 0,
            y: self.bar.y,
            w: self.width,
            h: height as i16,
        }
    }
}

// A recorded list seeds the outside checksum on the first frame. Only
// subsequent progress frames may reuse it.
pub fn repeat(state: &State) -> bool {
    match state.kind {
        FONTS => state.processed > 0,
        OTA | SD => state.last_percent <= 100,
        _ => false,
    }
}

/// None retains the last frame. A zero-height rectangle draws the whole scene.
#[cfg(not(feature = "band-only"))]
pub fn buffered(
    state: &State,
    scene: &mut SceneView,
    next: &mut u32,
    measure: impl FnOnce(&SceneView) -> Metrics,
) -> Option<Rect> {
    if scene.refresh == Refresh::None as u8 {
        return None;
    }
    // The buffered cache screen also measures a possible bar.
    let last = state.last_percent;
    if !repeat(state) && !(state.kind == CACHE && last <= 100) {
        return Some(Rect::default());
    }
    let metrics = measure(scene);
    let region = metrics.region();
    if metrics.a4 && matches!(state.kind, OTA | SD) {
        if region.h != 0 && *next / 10 == last / 10 {
            return None;
        }
        if region.h == 0 && last >= 10 {
            scene.refresh = Refresh::Full as u8;
            *next = 101;
        }
    }
    Some(region)
}
