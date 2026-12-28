// SAFETY(unsafe_code): Only the input task constructs InputVisit. Metrics borrows a live rendering under the render guard.
use super::{app, Model, Owner, Visit};
use crust_app::settings_widgets::text_view;

pub(super) struct InputVisit<'a>(pub(super) &'a Owner);
impl Visit for InputVisit<'_> {
    fn with_model<R>(&self, f: impl FnOnce(&mut Model) -> R) -> R {
        self.0.model.with(f)
    }
    fn repaint(&self) {
        app::request_update();
    }
    fn haptic(&self) {
        unsafe { (app().runtime.touch_feedback)(0) }
    }
    fn activate(&self, row: i32) {
        unsafe { self.0.activate(row) }
    }
}

// During preparation the kit can read labels, families and sizes. Do not
// borrow the entire frame while its output slots are on loan to the writer.
pub(super) struct Metrics<'a>(pub(super) &'a Owner);
impl text_view::Metrics for Metrics<'_> {
    fn width(&self, h: u32, font: i32, bold: u8) -> i32 {
        unsafe {
            self.0
                .text(h)
                .map_or(-1, |t| app().resources.text_width(t, font, bold))
        }
    }
    fn height(&self, h: u32, font: i32, bold: u8, lines: u8, w: i16) -> i32 {
        unsafe {
            self.0.text(h).map_or(-1, |t| {
                app()
                    .resources
                    .wrapped_height(t, font, w, bold, lines)
                    .into()
            })
        }
    }
    fn line(&self, font: i32) -> i32 {
        unsafe { app().resources.line_height(font) }
    }
}
