use super::*;
use resources::{xp_update_label, xp_update_row, Canvas};
use xp_ui::{
    ffi::{Buffer, SceneView},
    scene::{Error, Rect},
    settings::settings_ffi as rows,
    updates::{ffi, view, Layout},
};
#[cfg(all(
    feature = "display-uc8253",
    target_os = "none",
    not(feature = "app-test")
))]
#[path = "replay.rs"]
mod replay;

extern "C" {
    fn xp_update_bands() -> bool;
    fn xp_update_layout(c: Raw, percent: u32, l: *mut Layout, count: *mut u16) -> *mut Feedback;
    fn xp_update_unlend(c: Raw);
    fn xp_update_reserve(c: Raw, n: u16, b: *mut Buffer) -> bool;
    #[cfg(not(feature = "band-only"))]
    fn xp_update_region(c: Raw) -> Rect;

}
fn host() -> settings::NativeHost {
    settings::NativeHost {
        app: app().unwrap(),
    }
}
unsafe extern "C" fn width(_: Raw, s: *const c_char, f: i32, b: u8) -> i32 {
    host().width(CStr::from_ptr(s), f, b)
}
unsafe extern "C" fn height(_: Raw, s: *const c_char, f: i32, b: u8, n: u8, w: i16) -> i32 {
    host().height(CStr::from_ptr(s), f, b, n, w)
}
unsafe extern "C" fn line(_: Raw, f: i32) -> i32 {
    host().line(f)
}
/// A build without a recorded list.
#[cfg(not(all(
    feature = "display-uc8253",
    target_os = "none",
    not(feature = "app-test")
)))]
struct Buffered {
    region: Rect,
}
impl Screen {
    #[inline(never)]
    unsafe fn build(&self, s: &State, scene: &mut SceneView) -> Option<*mut Feedback> {
        let c = self.canvas;
        let mut layout = MaybeUninit::uninit();
        let mut count = 0;
        Canvas::locked(c).prepare(s);
        let next = xp_update_layout(c, s.percent(), layout.as_mut_ptr(), &mut count);
        let io = Drawing {
            rows: rows::Services {
                context: c,
                row: Some(xp_update_row),
                width: Some(width),
                height: Some(height),
                line: Some(line),
                count,
                reserved: 0,
            },
        };
        let mut n = if self.kind == Kind::Fonts { 71 } else { 20 };
        let mut buffer = MaybeUninit::uninit();
        while xp_update_reserve(c, n, buffer.as_mut_ptr()) {
            match ffi::build(s, layout.as_ptr(), &io, buffer.as_ptr(), next, scene) {
                1 => return Some(next),
                2 => n = buffer.assume_init_ref().command_capacity + 16,
                _ => break,
            }
        }
        None
    }
    // The render task owns both loans. On a retained frame do not touch the
    // receipt or the command arena. Release the visit lock before the transfer.
    #[inline(never)]
    pub(super) unsafe fn draw(&self) {
        let guard = self.lock();
        let bands = xp_update_bands();
        let old = self.model.with(|m| m.state);
        if bands && view::keeps_frame(&old) {
            return;
        }
        #[cfg(all(
            feature = "display-uc8253",
            target_os = "none",
            not(feature = "app-test")
        ))]
        let previous = replay::previous(self.canvas);
        let mut scene: SceneView = mem::zeroed();
        let Some(next) = self.build(&old, &mut scene) else {
            xp_update_unlend(self.canvas);
            self.model.with(|m| m.reject(bands));
            return;
        };
        #[cfg(all(
            feature = "display-uc8253",
            target_os = "none",
            not(feature = "app-test")
        ))]
        let list = if bands {
            replay::install(self.canvas, &scene, previous)
        } else {
            None
        };
        #[cfg(not(all(
            feature = "display-uc8253",
            target_os = "none",
            not(feature = "app-test")
        )))]
        let list: Option<Buffered> = None;
        let status = if list.is_some() {
            1
        } else {
            #[cfg(feature = "band-only")]
            {
                0
            }
            #[cfg(not(feature = "band-only"))]
            {
                resources::buffered(self.canvas, &old, &mut scene, next)
            }
        };
        xp_update_unlend(self.canvas);
        if status == 2 {
            return;
        }
        if status == 0 {
            self.model.with(|m| m.reject(bands));
            return;
        }
        if !self.model.with(|m| m.publish(&old, &*next)) {
            self.request(false)
        }
        drop(guard);
        #[cfg(feature = "band-only")]
        let region = list.as_ref().map_or(Rect::default(), |list| list.region);
        #[cfg(not(feature = "band-only"))]
        let region = list
            .as_ref()
            .map_or_else(|| xp_update_region(self.canvas), |list| list.region);
        if scene.refresh == 1 && region.h != 0 && (!bands || repeat_progress(&old)) {
            super::super::catalog::shell::update_window(region)
        } else if scene.refresh != 0 {
            (self.app.resources.refresh)(scene.refresh)
        }
        #[cfg(all(
            feature = "display-uc8253",
            target_os = "none",
            not(feature = "app-test")
        ))]
        if let Some(list) = list {
            list.finish(self.canvas, name(self.kind).to_str().unwrap_or(""))
        }
    }
}

// Seed the outside checksum even on a first paint, but only reuse a matching
// window on subsequent progress updates.
fn repeat_progress(state: &State) -> bool {
    match state.kind {
        FONTS => state.processed > 0,
        OTA | SD => state.last_percent <= 100,
        _ => false,
    }
}

struct Drawing {
    rows: rows::Services,
}
impl Drawing {
    fn text(&self, id: u32) -> Result<&CStr, Error> {
        // SAFETY: the canvas pins each NUL-terminated resource for this build.
        unsafe {
            let ptr = xp_update_label(self.rows.context, id);
            if ptr.is_null() {
                return Err(Error::Invalid);
            }
            Ok(CStr::from_ptr(ptr))
        }
    }
}
impl xp_ui::updates::Drawing for Drawing {
    fn rows(&self) -> rows::Services {
        self.rows
    }
    fn valid(&self) -> bool {
        true
    }
    fn present(&self, id: u32) -> Result<bool, Error> {
        Ok(!self.text(id)?.is_empty())
    }
    fn measure(&self, id: u32, font: i32, bold: u8) -> Result<i32, Error> {
        let w = host().width(self.text(id)?, font, bold);
        (0..=32767).contains(&w).then_some(w).ok_or(Error::Invalid)
    }
    fn height(&self, id: u32, font: i32, width: i16, bold: u8, lines: u8) -> Result<i16, Error> {
        let h = host().height(self.text(id)?, font, bold, lines, width) as i16;
        (0..=4096).contains(&h).then_some(h).ok_or(Error::Invalid)
    }
}
