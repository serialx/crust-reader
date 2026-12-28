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
        confirm: bool,
        l: *mut Layout,
        versions: *mut *const c_char,
        counts: *mut u32,
    ) -> *mut Feedback;
    fn xp_update_reserve(c: Raw, n: u16, b: *mut Buffer) -> bool;
    #[cfg(not(feature = "band-only"))]
    fn xp_update_region(kind: u8, bar: *const Rect) -> progress::Metrics;
    #[cfg(not(feature = "band-only"))]
    fn xp_update_buffered(
        c: Raw,
        scene: &SceneView,
        region: Rect,
        labels: *const *const c_char,
        rows: *const rows::DataRow,
        count: usize,
    ) -> u8;
}
const PROGRESS: u32 = 0x80000003;
fn bar(commands: &[xp_ui::scene::Command]) -> *const Rect {
    commands
        .iter()
        .find(|c| c.resource == PROGRESS)
        .map_or(ptr::null(), |c| &c.rect)
}
unsafe extern "C" fn label(c: Raw, id: u32) -> *const c_char {
    (*c.cast::<Content>()).view.text(id)
}
unsafe extern "C" fn row(c: Raw, i: u16, out: *mut rows::DataRow) -> u8 {
    let Some(value) = (*c.cast::<Content>()).view.rows.as_slice().get(i as usize) else {
        return 0;
    };
    out.write(*value);
    1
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
extern "C" fn line(_: Raw, f: i32) -> i32 {
    host().line(f)
}
unsafe extern "C" fn text_height(c: Raw, id: u32, f: i32, w: i16, b: u8, n: u8) -> i16 {
    height(c, label(c, id), f, b, n, w) as i16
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
        let mut layout = Layout::default();
        let mut versions = [ptr::null(); 2];
        let mut counts = [0; 2];
        let owner = c.cast::<Content>();
        let data = &mut (*owner).view;
        data.painting = *s;
        let next = xp_update_layout(
            c,
            s.kind == OTA && s.phase == ota::CONFIRM,
            &mut layout,
            versions.as_mut_ptr(),
            counts.as_mut_ptr(),
        );
        next.write(Feedback::default());
        data.prepare(
            &(*owner).catalogue,
            versions.map(|v| CStr::from_ptr(v)),
            counts,
        );
        let count = data.rows.len() as u16;
        let l = &mut layout.list;
        if s.popup() {
            l.safe = xp_ui::utility::option_area(
                l.list.area,
                l.hints_height,
                crate::app::frontlight::xp_panel_orientation(),
            );
        }
        let style = &mut l.list;
        let tokens = crate::app::theme_tokens::refresh(style.row_height);
        if l.touch != 0 {
            style.row_height = 0
        }
        style.row_gap = tokens.gap;
        style.inset = tokens.inset;
        style.padding = tokens.padding;
        style.radius = tokens.radius;
        style.selection = tokens.selection;
        style.bold = tokens.bold.into();
        l.help_font = 1322569422;
        let io = Services {
            rows: rows::Services {
                context: c,
                row: Some(row),
                width: Some(width),
                height: Some(height),
                line: Some(line),
                count,
                reserved: 0,
            },
            context: c,
            text: Some(label),
            text_height: Some(text_height),
        };
        let mut n = if self.kind == Kind::Fonts { 71 } else { 20 };
        let mut buffer = MaybeUninit::uninit();
        while xp_update_reserve(c, n, buffer.as_mut_ptr()) {
            match ffi::build(s, &layout, &io, buffer.as_ptr(), next, scene) {
                1 => {
                    (*c.cast::<Content>()).view.selected = (*next).list.selected;
                    return Some(next);
                }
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
            (*self.canvas.cast::<Content>()).view.status = Default::default();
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
                    xp_update_region(
                        old.kind,
                        bar(core::slice::from_raw_parts(
                            scene.commands,
                            scene.command_count as usize,
                        )),
                    )
                }) {
                    None => 2,
                    Some(region) => {
                        buffered_region = region;
                        let c = &*self.canvas.cast::<Content>();
                        let commands = core::slice::from_raw_parts(
                            scene.commands,
                            scene.command_count as usize,
                        );
                        let labels = buffered(c, commands, (*next).list.selected);
                        xp_update_buffered(
                            self.canvas,
                            &scene,
                            region,
                            labels.as_ptr(),
                            c.view.rows.as_ptr(),
                            c.view.rows.len(),
                        )
                    }
                }
            }
        };
        (*self.canvas.cast::<Content>()).view.status = Default::default();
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

#[cfg(not(feature = "band-only"))]
fn buffered(c: &Content, commands: &[xp_ui::scene::Command], selected: i32) -> [*const c_char; 36] {
    let kind = commands
        .iter()
        .find(|c| c.resource == 0x80000002)
        .map_or(0, |c| c.font);
    let chrome = c.view.chrome(&c.catalogue, kind as u8, selected);
    core::array::from_fn(|i| {
        if i < 6 {
            chrome[i]
        } else {
            c.view.text(0x40000000 + (i - 6) as u32)
        }
    })
}
