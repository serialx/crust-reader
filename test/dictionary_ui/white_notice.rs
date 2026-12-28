// Run the device-only notice against the same physical failures as PopupReplay.h.
// Each case runs synchronously on this thread, including the display's feed.
use std::{
    cell::{RefCell, UnsafeCell},
    ffi::c_void,
    fmt::Write,
    mem::MaybeUninit,
    ptr::{self, NonNull},
    sync::atomic::{AtomicU32, Ordering},
};
use xp_ui::{dictionary::popup::Layout, scene::Rect};

extern crate self as xp_core;
mod i18n {
    pub mod ids {
        pub const STR_BACK: u16 = 1;
        pub const STR_INDEX_FAILED: u16 = 2;
        pub const STR_BT_BUILD_REFUSED: u16 = 3;
    }
}

#[derive(Debug, Default, Copy, Clone, PartialEq, Eq)]
enum Case {
    #[default]
    Normal,
    DenyOwner,
    DenyStrip,
    DenySlot,
    DenyPlan,
    Install,
    Unlocked,
    BadStrip,
    Inversion,
    Generation,
    Transfer,
    Pin,
    End,
    Metrics,
    StaleSd,
    StaleResident,
    Unready,
    Failed,
    Reloaded,
    Degraded,
    Bound,
    Abort,
}
use Case::*;
#[derive(Default)]
struct Trace {
    fault: Case,
    layout: Layout,
    events: String,
    shown: Option<usize>,
    chapter: Vec<&'static str>,
    paint: String,
    active: *mut DisplaySource,
    acquired: Vec<char>,
    second: bool,
    sd: bool,
    metrics: bool,
}
thread_local! { static TRACE: RefCell<Trace> = RefCell::default(); }
fn state<T>(f: impl FnOnce(&mut Trace) -> T) -> T {
    TRACE.with_borrow_mut(f)
}
fn fault() -> Case {
    state(|s| s.fault)
}
fn event(c: char) {
    state(|s| {
        if c == 'F' {
            s.chapter.push("fast");
        }
        s.events.push(c);
    });
}
fn take(c: char) -> bool {
    event(c);
    state(|s| {
        if matches!(
            (s.fault, c),
            (DenyOwner, 'O') | (DenyStrip, 'A') | (DenySlot, 'S') | (DenyPlan, 'P')
        ) {
            return false;
        }
        s.acquired.push(c);
        true
    })
}
fn release(c: char) {
    state(|s| assert_eq!(s.acquired.pop(), Some(c)));
}
struct Buffer(char, Box<[UnsafeCell<u64>]>);
impl Buffer {
    fn allocate(_: &Resources, domain: u8, n: usize) -> Option<Self> {
        assert_eq!(domain, abi::MEMORY_DEFAULT);
        let kind = match n {
            248 => 'O',
            7920 | 8000 => 'A',
            n if n == std::mem::size_of::<(Box<Plan>, u32)>() => 'S',
            _ => panic!("unexpected size {n}"),
        };
        take(kind).then(|| {
            Self(
                kind,
                (0..n.div_ceil(8)).map(|_| UnsafeCell::new(0)).collect(),
            )
        })
    }
    fn as_ptr(&self) -> *mut u8 {
        self.1.as_ptr().cast_mut().cast()
    }
}
impl Drop for Buffer {
    fn drop(&mut self) {
        release(self.0)
    }
}
type Raw = *mut c_void;
struct Plan(String);
impl Drop for Plan {
    fn drop(&mut self) {
        release('P')
    }
}
fn xp_ui_plan_create(w: u16, h: u16, b: usize) -> *mut Plan {
    let g = BandGeometry::current();
    assert_eq!((w as usize, h as usize, b), (g.width, g.height, 24560));
    if take('P') {
        Box::into_raw(Box::new(Plan(String::new())))
    } else {
        ptr::null_mut()
    }
}
fn xp_ui_plan_ready(_: &Plan) -> bool {
    fault() != Unready
}
fn xp_ui_plan_replay(p: &Plan, t: &GlyphTarget) -> bool {
    event('B');
    let (y, rows, bytes) = if fault() == Transfer {
        (0, 80, 8000)
    } else {
        (480, 48, 4752)
    };
    assert_eq!(
        (t.origin_y, t.rows, t.strip, t.buffer_len),
        (y, rows, 1, bytes)
    );
    assert!(
        unsafe { std::slice::from_raw_parts(t.buffer, bytes as usize) }
            .iter()
            .all(|&b| b == 255)
    );
    state(|s| s.paint = p.0.clone());
    fault() != BadStrip
}
mod ui_plan {
    pub(super) use super::Plan;
    pub fn xp_ui_plan_shape(p: &mut Plan, cmd: &xp_ui::scene::Command, clip: i32, o: u8) {
        assert_eq!((clip, o), (29, 2));
        let r = cmd.rect;
        p.0 += &format!(
            " F {} {} {} {} {} {}",
            r.x, r.y, r.w, r.h, cmd.radius, cmd.paint
        );
    }
}
struct Run;
impl Run {
    fn new(_: &Target, _: bool) -> Self {
        Self
    }
    fn width_styled(&self, _: i32, _: &[u8], _: u8) -> i32 {
        state(|s| {
            let w = if s.second { 177 } else { 113 };
            write!(s.events, "W{w}").unwrap();
            w
        })
    }
    fn height(&self, _: i32) -> i32 {
        event('H');
        state(|s| if s.second { 31 } else { 23 })
    }
    unsafe fn paint_styled(
        &self,
        _: i32,
        x: i32,
        y: i32,
        text: &[u8],
        bold: u8,
        black: bool,
        raw: Raw,
    ) {
        match text {
            b"first" => (),
            b"invalid" => state(|s| s.chapter.push("invalid")),
            b"radio" => state(|s| s.chapter.push("radio")),
            _ => panic!("unexpected popup"),
        }
        (*raw.cast::<Plan>()).0 += &format!(" T {x} {y} first {bold} {}", black as u8);
        if matches!(fault(), StaleSd | StaleResident) {
            GEN.fetch_add(1, Ordering::Release);
        }
    }
}
#[derive(Default)]
struct Facts {
    layout: Layout,
}
#[derive(Clone, Copy)]
struct Text(&'static [u8]);
impl Text {
    fn from_cstr(value: &'static std::ffi::CStr) -> Self {
        Self(value.to_bytes())
    }
    fn from_bytes(b: &'static [u8]) -> Self {
        Self(b)
    }
    fn bytes(self) -> Option<&'static [u8]> {
        Some(self.0)
    }
}
static GEN: AtomicU32 = AtomicU32::new(1);
struct Font;
struct Registry {
    generation: &'static AtomicU32,
}
mod font_registry {
    pub struct Owner {
        pub(super) registry: super::Registry,
    }
}
static FONT: font_registry::Owner = font_registry::Owner {
    registry: Registry { generation: &GEN },
};
impl Font {
    fn get(&self) -> *const font_registry::Owner {
        &FONT
    }
}
mod font_sd {
    use super::*;
    pub fn control(_: *const font_registry::Owner) -> Font {
        Font
    }
    impl Font {
        pub fn face(&self, _: i32) -> Option<()> {
            state(|s| s.sd.then_some(()))
        }
    }
}
struct Options {
    rows: Rows,
}
struct Rows {
    ui_font: i32,
}
static XP_EPUB_OPTIONS: Options = Options {
    rows: Rows { ui_font: 12 },
};
struct PixelCheck;
impl PixelCheck {
    fn begin(_: *const font_registry::Owner) -> Option<Self> {
        (fault() != Pin).then_some(Self)
    }
    fn finish(self) -> Option<()> {
        (fault() != End).then_some(())
    }
}
mod files {
    use super::*;
    pub fn xp_font_files_begin(_: *const font_registry::Owner) -> bool {
        state(|s| {
            assert!(!s.metrics);
            s.metrics = s.fault != Metrics;
            s.metrics
        })
    }
    pub fn xp_font_files_cancel(_: *const font_registry::Owner) {
        state(|s| {
            assert!(s.metrics);
            s.metrics = false;
        });
    }
}
enum ScreenPixels {
    Failed,
    Reloaded,
    Bound,
    Degraded,
}
mod screen {
    use super::*;
    pub fn xp_font_screen_load_pixels(
        _: *const font_registry::Owner,
        mode: u8,
        raw: Raw,
    ) -> ScreenPixels {
        assert!(state(|s| s.metrics));
        assert_eq!(mode, 1);
        assert_eq!(raw.is_null(), fault() == StaleSd);
        match fault() {
            StaleSd | Failed => ScreenPixels::Failed,
            Reloaded => ScreenPixels::Reloaded,
            Degraded => ScreenPixels::Degraded,
            Bound => ScreenPixels::Bound,
            _ => unreachable!(),
        }
    }
}
struct BandGeometry {
    width: usize,
    height: usize,
    stride: usize,
}
impl BandGeometry {
    fn current() -> Self {
        if fault() == Transfer {
            return Self {
                width: 800,
                height: 480,
                stride: 100,
            };
        }
        Self {
            width: 792,
            height: 528,
            stride: 99,
        }
    }
    fn first(&self) -> usize {
        if self.width == 800 {
            0
        } else {
            480
        }
    }
    fn first_rows(&self) -> usize {
        (self.height - self.first()).min(80)
    }
}
#[derive(Default)]
struct GlyphTarget {
    width: i32,
    height: i32,
    stride: i32,
    strip: u8,
    scanning: u8,
    plane: u8,
    clip: i32,
    orientation: u8,
    buffer: *mut u8,
    buffer_len: u32,
    origin_y: i32,
    rows: i32,
}
struct Target {
    glyphs: GlyphTarget,
    fonts: *const font_registry::Owner,
    inverted: u8,
}
fn target() -> (Target, bool) {
    let g = BandGeometry::current();
    (
        Target {
            glyphs: GlyphTarget {
                width: g.width as i32,
                height: g.height as i32,
                stride: g.stride as i32,
                clip: 29,
                orientation: 2,
                ..Default::default()
            },
            fonts: &FONT,
            inverted: 0,
        },
        true,
    )
}
mod page_render {
    pub mod direct {
        pub unsafe fn xp_native_render_target(out: *mut crate::Target) {
            out.write(crate::target().0)
        }
    }
}
struct DisplaySource {
    struct_size: u32,
    scratch: *mut u8,
    capacity: u32,
    rows: u16,
    width: u16,
    ctx: Raw,
    paint: Option<unsafe extern "C" fn(Raw, *mut u8, u16, u16) -> u32>,
}
enum Query {
    Inverted,
    IsUc8279,
}
struct Leaves {
    log: fn(u8, Text, Text),
}
impl Leaves {
    fn log_line(&self, severity: u8, origin: Text, text: Text) {
        (self.log)(severity, origin, text)
    }
    fn query(&self, q: Query) -> u32 {
        match q {
            Query::Inverted => (fault() == Inversion) as u32,
            Query::IsUc8279 => 1,
        }
    }
    fn source(&self, p: *mut DisplaySource) -> bool {
        event(if p.is_null() { 'D' } else { 'I' });
        if fault() == Install {
            return false;
        }
        if !p.is_null() && fault() == Generation {
            GEN.fetch_add(1, Ordering::Release);
        }
        state(|s| {
            assert_ne!(p.is_null(), s.active.is_null());
            s.active = p;
            if p.is_null() && !s.chapter.is_empty() {
                s.chapter.push("detach");
            }
        });
        true
    }
}
struct Resources {
    font_owner: Font,
    refresh: fn(u8),
    popup_facts: fn(&mut Facts),
}
impl Resources {
    fn translate(&self, id: u16) -> Text {
        use i18n::ids::*;
        Text(match id {
            STR_BACK => b"Back",
            STR_INDEX_FAILED => b"invalid",
            STR_BT_BUILD_REFUSED => b"radio",
            _ => panic!("unexpected label"),
        })
    }
    fn translate_terminated(&self, id: u16) -> Text {
        self.translate(id)
    }
    // There is no active target for a direct footer on a band-only panel.
    fn draw_footer(&self, _: &[Text; 4]) {}
}
struct Runtime {
    render_owned_by_current_task_retire_p18: fn() -> u8,
}
mod abi {
    pub const MEMORY_DEFAULT: u8 = 0;
}
mod app {
    use super::*;
    pub struct App {
        pub(super) resources: &'static Resources,
        pub(super) runtime: Runtime,
        pub(super) epub: &'static Leaves,
    }
    pub fn app() -> Option<&'static App> {
        static APP: App = App {
            resources: &Resources {
                font_owner: Font,
                popup_facts: |f| f.layout = state(|s| s.layout),
                refresh: |kind| unsafe {
                    assert_eq!(kind, xp_ui::scene::Refresh::Fast as u8);
                    event('F');
                    let source = &*state(|s| s.active);
                    let g = BandGeometry::current();
                    assert_eq!(
                        (
                            source.struct_size as usize,
                            source.capacity,
                            source.rows,
                            source.width
                        ),
                        (
                            size_of::<DisplaySource>(),
                            (80 * g.stride) as u32,
                            80,
                            g.width as u16
                        )
                    );
                    let feed = source.paint.unwrap();
                    if fault() == Transfer {
                        for (y, n) in [(0, 0), (480, 49), (320, 81), (400, 80)] {
                            assert_eq!(feed(source.ctx, source.scratch, y, n), 1);
                        }
                    } else if fault() == Abort {
                        feed(source.ctx, ptr::null_mut(), 480, 48);
                        unreachable!("invalid X3 feed returned");
                    } else {
                        assert_eq!(feed(source.ctx, source.scratch, 480, 48), 0);
                    }
                },
            },
            runtime: Runtime {
                render_owned_by_current_task_retire_p18: || {
                    event('L');
                    state(|s| s.second = true);
                    (fault() != Unlocked) as u8
                },
            },
            epub: &Leaves {
                log: |severity, origin, message| {
                    assert_eq!((severity, origin.0, fault()), (1, &b"FBF"[..], Degraded));
                    assert!(message.0.starts_with(b"Popup used"));
                },
            },
        };
        Some(&APP)
    }
    mod abi {
        pub(super) use crate::Text;
    }
    pub mod scene {
        mod list {
            pub fn log_failure(_: ()) {}
        }
        pub mod overlay {
            include!("layer.inc");
        }
    }
    pub mod hints {
        use super::*;
        pub struct Recording;
        impl Recording {
            pub fn sample(
                slot: &mut MaybeUninit<Self>,
                clip: Rect,
                labels: impl FnOnce() -> [Text; 4],
            ) -> &mut Self {
                assert_eq!((clip.x, clip.y, clip.w, clip.h), (0, 0, 528, 792));
                assert_eq!(labels().map(|t| t.0), [&b"Back"[..], b"", b"", b""]);
                slot.write(Self)
            }
            pub fn paint(&mut self, _: &Resources, plan: Raw) {
                assert!(!plan.is_null());
                state(|s| s.chapter.push("Back"));
            }
        }
    }
    pub mod popup {
        use super::*;
        include!("popup_notice.inc");
    }
    pub mod epub {
        pub mod chapter {
            use crate::{i18n::ids, *};
            mod app_abi {
                pub(super) type TerminatedText = crate::Text;
            }
            pub struct Reader {
                pub resources: &'static Resources,
            }
            struct Geometry {
                width: i32,
                height: i32,
            }
            impl Reader {
                fn overlay_geometry(&self) -> Geometry {
                    Geometry {
                        width: 528,
                        height: 792,
                    }
                }
                fn book_clear(&self, _: ()) {
                    state(|s| s.chapter.push("clear"));
                }
                fn book_popup(&self, id: u16) {
                    let text = self.resources.translate(id);
                    state(|s| {
                        s.chapter
                            .extend([std::str::from_utf8(text.0).unwrap(), "fast"])
                    });
                }
            }
            include!("chapter.inc");
            pub fn draw(radio: bool) {
                Reader {
                    resources: super::super::app().unwrap().resources,
                }
                .error(radio, ());
            }
        }
        pub mod book_owner {
            pub mod log {
                pub fn message(_: &crate::Leaves, _: u8, _: &[u8], _: std::fmt::Arguments) {}
            }
        }
        pub mod render_resources {
            pub mod renderer {
                pub fn source_lost() -> ! {
                    assert_eq!(crate::fault(), crate::Abort);
                    std::process::exit(42)
                }
            }
        }
        pub mod option_popup {
            pub mod white {
                use crate::*;
                include!("white_notice.inc");
            }
        }
    }
    pub fn invoke() {
        assert!(unsafe { popup::white_popup(Text(b"first")) });
    }
}
fn main() {
    if std::env::args().nth(1).as_deref() == Some("abort") {
        state(|s| s.fault = Abort);
        app::invoke();
        unreachable!("X3 failed to abandon transfer");
    }
    for line in std::io::stdin().lines() {
        let row = line.unwrap();
        let [ratio, mx, my, frame, radius, baseline, bold, inverted]: [i32; 8] = row
            .split_whitespace()
            .map(|s| s.parse().unwrap())
            .collect::<Vec<_>>()
            .try_into()
            .unwrap();
        // Keep the order of whiteChecks in PopupReplay.h, including both repeats.
        let cases = [
            Normal,
            DenyOwner,
            DenyStrip,
            DenySlot,
            DenyPlan,
            Install,
            Unlocked,
            BadStrip,
            Inversion,
            Generation,
            Transfer,
            Pin,
            End,
            Metrics,
            StaleSd,
            StaleResident,
            Unready,
            Failed,
            Reloaded,
            Degraded,
            Bound,
            Normal,
            Normal,
        ];
        for (index, &fault) in cases.iter().enumerate() {
            state(|s| {
                *s = Trace {
                    fault,
                    sd: matches!(
                        fault,
                        Metrics | StaleSd | Failed | Reloaded | Degraded | Bound
                    ),
                    layout: Layout {
                        screen: xp_ui::scene::Rect {
                            x: 0,
                            y: 0,
                            w: 528,
                            h: 792,
                        },
                        font: 12,
                        top_ratio: f32::from_bits(ratio as u32),
                        margin_x: mx as i16,
                        margin_y: my as i16,
                        frame: frame as i16,
                        radius: radius as i16,
                        text_y: baseline as i16,
                        bold: bold as u8,
                        inverted: inverted as u8,
                        ..Default::default()
                    },
                    ..Default::default()
                }
            });
            app::invoke();
            state(|s| {
                assert!(s.active.is_null() && s.acquired.is_empty() && !s.metrics);
                println!("{}{}", s.events, if index < 7 { "" } else { &s.paint });
            });
        }
        for (radio, text) in [(false, "invalid"), (true, "radio")] {
            for fault in [Normal, Bound, DenyPlan] {
                state(|s| {
                    *s = Trace {
                        layout: s.layout,
                        sd: fault == Bound,
                        fault,
                        ..Default::default()
                    }
                });
                app::epub::chapter::draw(radio);
                state(|s| {
                    assert!(s.active.is_null() && s.acquired.is_empty() && !s.metrics);
                    if fault == DenyPlan {
                        assert_eq!(s.chapter, ["clear"]);
                    } else {
                        assert_eq!(
                            s.chapter,
                            ["clear", "Back", text, "fast", "publish", "detach", "Back", text]
                        );
                    }
                });
            }
        }
    }
}
