use super::*;
#[path = "progress.rs"]
mod progress;
use xp_ui::{
    ffi::{Buffer, SceneView},
    scene::Rect,
    settings::settings_ffi as rows,
    updates::{ffi, view, Layout, Services},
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
    fn xp_update_layout(
        c: Raw,
        s: *const State,
        percent: u32,
        l: *mut Layout,
        count: *mut u16,
    ) -> *mut Feedback;
    fn xp_update_unlend(c: Raw);
    fn xp_update_label(c: Raw, id: u32) -> *const c_char;
    fn xp_update_row(c: Raw, i: u16, row: *mut rows::DataRow) -> u8;
    fn xp_update_reserve(c: Raw, n: u16, b: *mut Buffer) -> bool;
    #[cfg(not(feature = "band-only"))]
    fn xp_update_region(c: Raw, scene: &SceneView) -> progress::Metrics;
    #[cfg(not(feature = "band-only"))]
    fn xp_update_buffered(c: Raw, scene: &SceneView, region: Rect) -> u8;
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
unsafe extern "C" fn text_height(c: Raw, id: u32, f: i32, w: i16, b: u8, n: u8) -> i16 {
    height(c, xp_update_label(c, id), f, b, n, w) as i16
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
        let next = xp_update_layout(c, s, s.percent(), layout.as_mut_ptr(), &mut count);
        let io = Services {
            rows: rows::Services {
                context: c,
                row: Some(xp_update_row),
                width: Some(width),
                height: Some(height),
                line: Some(line),
                count,
                reserved: 0,
            },
            context: c,
            text: Some(xp_update_label),
            text_height: Some(text_height),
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
        #[cfg(not(feature = "band-only"))]
        let mut buffered_region = Rect::default();
        let status = if list.is_some() {
            1
        } else {
            #[cfg(feature = "band-only")]
            {
                0
            }
            #[cfg(not(feature = "band-only"))]
            {
                // SAFETY: the lock pins the scene and the unpublished feedback bank.
                // Measurement reads only the commands, theme and painting state.
                match progress::buffered(&old, &mut scene, &mut (*next).last_percent, |scene| {
                    xp_update_region(self.canvas, scene)
                }) {
                    None => 2,
                    Some(region) => {
                        buffered_region = region;
                        xp_update_buffered(self.canvas, &scene, region)
                    }
                }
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
        let region = list.as_ref().map_or(buffered_region, |list| list.region);
        if scene.refresh == 1 && region.h != 0 && (!bands || progress::repeat(&old)) {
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
