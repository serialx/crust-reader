//! Run the shipping XTC page, its rows and the list service in one scripted world.
#![allow(
    dead_code,
    unused_imports,
    unused_unsafe,
    private_interfaces,
    clippy::all
)]
use core::{
    ffi::{c_char, c_void, CStr},
    fmt::Write,
    ptr,
};
use std::alloc::{GlobalAlloc, Layout, System};
pub type Raw = *mut c_void;

extern "C" {
    fn p20_allocate(bytes: usize, fixed: bool) -> *mut u8;
    fn p20_free(data: *mut u8) -> bool;
    fn p20_armed() -> bool;
    fn p20_note(text: *const c_char, value: i32);
    fn p20_decode() -> u8;
    fn p20_raster() -> bool;
    fn p20_mask() -> bool;
    fn p20_exists() -> bool;
    fn p20_content(index: u32) -> u32;
    fn p20_identity() -> u32;
    fn p20_title(out: &mut app::app_abi::Text) -> bool;
    fn p20_label() -> *const u8;
    fn p20_error(text: *const u8, bytes: usize);
    fn p20_clock() -> u8;
    fn p20_inverted() -> bool;
    fn p20_scanning() -> u8;
    fn p20_geometry(out: *mut usize);
    fn p20_target(out: *mut c_void) -> bool;
    fn p20_page_target(out: *mut c_void);
    fn p20_operation(kind: u8, value: u32, half: bool);
}
/// Both languages allocate from the scripted heap. Setup code uses the ordinary one.
struct Heap;
unsafe impl GlobalAlloc for Heap {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        if p20_armed() {
            // Byte buffers have one size on every host. So has the block of the list frame.
            let bytes = layout.size();
            p20_allocate(bytes, layout.align() == 1 || bytes == 512)
        } else {
            System.alloc(layout)
        }
    }
    unsafe fn dealloc(&self, data: *mut u8, layout: Layout) {
        if !p20_free(data) {
            System.dealloc(data, layout)
        }
    }
}
#[global_allocator]
static HEAP: Heap = Heap;

pub fn note(text: &CStr, value: i32) {
    unsafe { p20_note(text.as_ptr(), value) }
}
fn mix(seed: u32, value: u32) -> u32 {
    let value = (seed ^ value).wrapping_mul(2654435761);
    value ^ value >> 15
}

// The root module stands for both library crates.
extern crate self as xp_core;
extern crate self as xp_ui;
#[path = "ROOT/rust/crates/xp-ui/src/scene.rs"]
pub mod scene;
pub mod ffi {
    pub struct SceneView {
        pub commands: *const crate::scene::Command,
        pub count: usize,
    }
}
pub mod boot {
    #[path = "ROOT/rust/crates/xp-ui/src/boot/view.rs"]
    pub mod view;
    include!("overlay.inc");
}
pub mod reader {
    pub mod status {
        include!("facts.inc");
    }
}
pub mod glyph {
    include!("glyph.inc");
}
pub mod book_io {
    pub mod xtc_reader {
        pub const MEMORY_ERROR: i32 = 8;
    }
}
#[path = "ROOT/rust/crates/xp-ffi/src/display/source.rs"]
pub mod display_source;
#[path = "ROOT/rust/crates/xp-ffi/src/app/stable_owner.rs"]
pub mod stable_owner;

pub mod page_render {
    pub mod band_geometry {
        pub struct BandGeometry {
            pub width: usize,
            pub height: usize,
            pub stride: usize,
            first: usize,
            rows: usize,
        }
        impl BandGeometry {
            pub fn current() -> Self {
                let mut g = [0; 5];
                unsafe { crate::p20_geometry(g.as_mut_ptr()) };
                let [width, height, stride, first, rows] = g;
                Self {
                    width,
                    height,
                    stride,
                    first,
                    rows,
                }
            }
            pub fn first(&self) -> usize {
                self.first
            }
            pub fn first_rows(&self) -> usize {
                self.rows
            }
        }
    }
    pub mod direct {
        #[repr(C)]
        pub struct Target {
            pub glyphs: crate::xp_core::glyph::GlyphTarget,
            pub fonts: *mut crate::font_registry::Owner,
        }
        /// The renderer has a font cache, and no scan runs.
        pub unsafe fn xp_native_render_target(out: *mut Target) -> u8 {
            crate::p20_page_target(out.cast());
            (*out).fonts = crate::font_registry::owner();
            1
        }
    }
    pub mod gray {
        pub unsafe fn snapshot() -> Option<super::direct::Target> {
            crate::snapshot()
        }
    }
}
unsafe fn snapshot() -> Option<page_render::direct::Target> {
    let mut out = core::mem::MaybeUninit::<page_render::direct::Target>::uninit();
    (*out.as_mut_ptr()).fonts = font_registry::owner();
    p20_target(out.as_mut_ptr().cast()).then(|| out.assume_init())
}
/// One font table that never changes.
pub mod font_registry {
    use core::sync::atomic::AtomicU32;
    pub struct Registry {
        pub generation: *const AtomicU32,
    }
    pub struct Owner {
        pub registry: Registry,
    }
    static GENERATION: AtomicU32 = AtomicU32::new(1);
    struct Shared(Owner);
    unsafe impl Sync for Shared {}
    static OWNER: Shared = Shared(Owner {
        registry: Registry {
            generation: &GENERATION,
        },
    });
    pub fn owner() -> *mut Owner {
        core::ptr::addr_of!(OWNER.0).cast_mut()
    }
}
pub mod font_runtime {
    use crate::font_registry::Owner;
    pub unsafe fn scanning(_: *mut Owner) -> u8 {
        crate::p20_scanning()
    }
    pub mod screen {
        use super::Owner;
        pub enum ScreenPixels {
            Failed,
            Resident,
            Reloaded,
            Bound,
            Degraded,
        }
        pub unsafe fn xp_font_screen_scan_pixels(_: *mut Owner) -> bool {
            true
        }
        pub unsafe fn xp_font_screen_pin_resident(_: *mut Owner) -> bool {
            true
        }
        pub unsafe fn xp_font_screen_end(_: *mut Owner) -> bool {
            true
        }
        pub unsafe fn xp_font_screen_load_pixels(_: *mut Owner, _: u8, plan: super::super::Raw) -> ScreenPixels {
            if plan.is_null() {
                ScreenPixels::Failed
            } else {
                ScreenPixels::Resident
            }
        }
    }
}
/// The recorded plan of the scripted world: a seed that marks its pixels.
pub mod ui_plan {
    use crate::{
        scene::{Command, Kind, Rect},
        stable_owner,
        xp_core::glyph::{Clip, GlyphTarget},
        xp_ui::ffi::SceneView,
        Raw,
    };
    #[repr(C)]
    pub struct Plan {
        pub seed: u32,
        clear: bool,
        pub refused: bool,
    }
    pub struct Recorder {
        pub context: Raw,
        pub valid: Option<unsafe extern "C" fn(Raw, u32, u32) -> bool>,
        pub resource: Option<
            unsafe extern "C" fn(Raw, *mut Plan, &Command, Rect, *const u8, usize) -> bool,
        >,
        pub preview: Raw,
    }
    pub mod files {
        use crate::font_registry::Owner;
        pub unsafe fn xp_font_files_begin(_: *mut Owner) -> bool {
            true
        }
        pub unsafe fn xp_font_files_cancel(_: *mut Owner) {}
    }
    pub unsafe fn xp_ui_plan_create(_: u16, _: u16, budget: usize) -> *mut Plan {
        assert!(budget == 24 * 1024);
        stable_owner::allocate(|p: *mut Plan| {
            p.write(Plan {
                seed: 77,
                clear: true,
                refused: false,
            })
        })
        .map_or(core::ptr::null_mut(), Box::into_raw)
    }
    pub unsafe fn xp_ui_plan_scene(
        plan: *mut Plan,
        scene: &SceneView,
        _: u8,
        _: Clip,
        recorder: &Recorder,
        truncated: Option<&mut bool>,
    ) -> bool {
        assert!(truncated.is_some());
        let commands = core::slice::from_raw_parts(scene.commands, scene.count);
        commands[1..].iter().all(|c| {
            assert!(c.kind == Kind::TextHandle as u8);
            recorder.valid.unwrap()(recorder.context, c.resource, c.generation)
                && recorder.resource.unwrap()(
                    recorder.context,
                    plan,
                    c,
                    commands[0].rect,
                    core::ptr::null(),
                    0,
                )
        })
    }
    pub fn xp_ui_plan_ready(plan: &Plan) -> bool {
        !plan.refused
    }
    pub fn xp_ui_plan_bytes(_: &Plan) -> usize {
        100
    }
    pub unsafe fn xp_ui_plan_replay(plan: &Plan, target: &GlyphTarget) -> bool {
        extern "C" {
            #[link_name = "xp_ui_plan_replay"]
            fn native(plan: &Plan, target: &GlyphTarget) -> bool;
        }
        native(plan, target)
    }
}

/// A page of the book: its heap blocks, and pixels that depend on file, page and plane.
pub mod xtc_owner {
    pub mod resident {
        use crate::{app::Raw, home_books::Owner, mix, stable_owner, xp_core::glyph::GlyphTarget};
        pub struct Resident {
            content: u32,
            bytes: Vec<u8>,
            merged: bool,
        }
        impl Drop for Resident {
            fn drop(&mut self) {
                crate::note(c"drop-page", 0)
            }
        }
        pub unsafe fn xp_xtc_resident_load(
            owner: *mut Owner,
            index: u32,
            generation: *mut u32,
            merged: bool,
        ) -> *mut Resident {
            // The heap blocks of a merged page are checked in test/xtc_owner/resident.
            crate::note(if merged { c"load-merged" } else { c"load" }, index as i32);
            let mut bytes = Vec::new();
            let error = &(*owner).0.error;
            if bytes.try_reserve_exact(96).is_err() {
                error.set(8);
                return core::ptr::null_mut();
            }
            match crate::p20_decode() {
                0 => {}
                code => {
                    error.set(if code == 2 { 8 } else { 3 });
                    return core::ptr::null_mut();
                }
            }
            let content = crate::p20_content(index);
            *generation = mix(*generation ^ index, content);
            stable_owner::allocate(|p: *mut Resident| p.write(Resident { content, bytes, merged }))
                .map_or_else(
                    || {
                        error.set(8);
                        core::ptr::null_mut()
                    },
                    Box::into_raw,
                )
        }
        pub unsafe fn xp_xtc_resident_paint(p: &Resident, t: &GlyphTarget, pass: u8) -> bool {
            assert!(t.strip == 1 && t.buffer_len as i32 == t.rows * t.stride && t.plane == 0);
            assert!(!p.merged || pass == 0);
            assert!((0..=2).contains(&pass) && t.origin_y >= 0 && t.origin_y + t.rows <= t.height);
            if !crate::p20_raster() {
                return false;
            }
            let c = &t.clip;
            let mut seed = p.content;
            for v in [
                u32::from(pass),
                t.orientation.into(),
                t.absolute.into(),
                c.left as u32,
                c.top as u32,
                c.right as u32,
                c.bottom as u32,
            ] {
                seed = mix(seed, v);
            }
            for i in 0..t.buffer_len as usize {
                let at = t.origin_y as usize * t.stride as usize + i;
                // A page draws over the cleared strip.
                *t.buffer.add(i) ^= (seed ^ at as u32 ^ (at >> 8) as u32) as u8;
            }
            true
        }
    }
}
/// The status bar: a mask over the top rows that shows the sampled facts and the title.
pub mod xtc_status {
    use crate::{
        app::abi::XpEpubStatus,
        mix, note,
        page_render::direct::Target,
        stable_owner,
        xp_core::glyph::GlyphTarget,
        xp_ui::{boot::XtcOverlay, reader::status::Facts},
    };
    pub struct XtcStatus(u32, u32);
    pub struct FrozenStatus(u32);
    impl Drop for XtcStatus {
        fn drop(&mut self) {
            note(c"drop-status", 0)
        }
    }
    impl Drop for FrozenStatus {
        fn drop(&mut self) {
            note(c"drop-mask", 0)
        }
    }
    unsafe fn seed(value: &XpEpubStatus, layout: &XtcOverlay) -> u32 {
        let title = value.title.bytes().unwrap();
        title.iter().fold(
            mix(value.page as u32, layout.padding_bottom as u32),
            |s, b| mix(s, u32::from(*b)),
        )
    }
    unsafe fn prepare(value: &XpEpubStatus, layout: &XtcOverlay) -> Option<Box<XtcStatus>> {
        crate::p20_mask().then_some(())?;
        stable_owner::allocate(|p: *mut XtcStatus| p.write(XtcStatus(seed(value, layout), 0)))
    }
    pub unsafe fn xp_xtc_status_prepare(
        facts: &mut Facts,
        value: &XpEpubStatus,
        layout: &XtcOverlay,
    ) -> *mut XtcStatus {
        facts.battery_percent = 50;
        note(c"status", value.page);
        prepare(value, layout).map_or(core::ptr::null_mut(), Box::into_raw)
    }
    pub unsafe fn xp_xtc_status_commit(status: &mut XtcStatus, facts: &Facts) {
        status.1 = mix(facts.battery_percent.into(), facts.clock[0].into());
    }
    unsafe fn overlay(value: u32, t: &GlyphTarget) {
        // The bar crosses a band boundary.
        for y in t.origin_y.max(70)..(t.origin_y + t.rows).min(95) {
            let row = (y - t.origin_y) as usize * t.stride as usize;
            for x in 0..t.stride as usize {
                *t.buffer.add(row + x) = (value ^ x as u32) as u8;
            }
        }
    }
    pub unsafe fn xp_xtc_status_overlay(status: &XtcStatus, t: &GlyphTarget) {
        overlay(mix(status.0, status.1), t)
    }
    pub unsafe fn xp_xtc_status_reproduce(
        facts: &Facts,
        value: &XpEpubStatus,
        layout: &XtcOverlay,
        target: &Target,
    ) -> *mut FrozenStatus {
        note(c"mask", target.glyphs.orientation.into());
        let Some(mut status) = prepare(value, layout) else {
            return core::ptr::null_mut();
        };
        xp_xtc_status_commit(&mut status, facts);
        stable_owner::allocate(|p: *mut FrozenStatus| {
            p.write(FrozenStatus(mix(status.0, status.1)))
        })
        .map_or(core::ptr::null_mut(), Box::into_raw)
    }
    pub unsafe fn xp_xtc_frozen_status_overlay(status: &FrozenStatus, t: &GlyphTarget) {
        overlay(status.0, t)
    }
}

pub mod home_books {
    use super::*;
    use core::cell::Cell;
    #[derive(Default)]
    pub struct State {
        pub error: Cell<i32>,
    }
    pub struct Owner(pub State);
    pub struct View {
        pub state: *const State,
    }
    /// The parser holds the file open until it is dropped.
    pub struct Xtc {
        pub owner: *mut Owner,
        pub parser: ptr::NonNull<Owner>,
    }
    impl Xtc {
        pub fn open(_: &app::Resources, path: &[u8]) -> Option<Self> {
            note(c"open", path.len() as i32);
            if !unsafe { p20_exists() } {
                return None;
            }
            let owner = unsafe {
                stable_owner::allocate(|p: *mut Owner| p.write(Owner(State::default())))
            }?;
            let owner = Box::into_raw(owner);
            Some(Self {
                owner,
                parser: ptr::NonNull::new(owner)?,
            })
        }
        pub fn view(&self) -> View {
            View {
                state: unsafe { ptr::addr_of!((*self.owner).0) },
            }
        }
    }
    impl Drop for Xtc {
        fn drop(&mut self) {
            note(c"close", 0);
            drop(unsafe { Box::from_raw(self.owner) })
        }
    }
}
#[derive(Default)]
pub struct Text(Vec<u8>);
impl Text {
    pub fn copy(bytes: &[u8]) -> Result<Self, ()> {
        let mut out = Vec::new();
        out.try_reserve_exact(bytes.len()).map_err(|_| ())?;
        out.extend_from_slice(bytes);
        Ok(Self(out))
    }
    pub fn bytes(&self) -> &[u8] {
        &self.0
    }
    pub fn wire(&self) -> app::app_abi::Text {
        app::app_abi::Text::from_bytes(&self.0)
    }
}
fn title() -> Option<app::app_abi::Text> {
    let mut out = app::app_abi::Text::from_bytes(b"");
    unsafe { p20_title(&mut out) }.then_some(out)
}

pub struct XtcPhysical {
    source_identity: unsafe fn(*mut home_books::Owner) -> u32,
}
/// The parts of the chapter layout that the error page reads.
pub mod xtc {
    pub use crate::NativeLayout as Layout;
}
#[derive(Default)]
pub struct NativeLayout {
    screen: scene::Rect,
    title_font: i32,
}
extern "C" {
    fn p20_screen(out: *mut i16) -> i32;
    fn p20_line(font: i32) -> i32;
    fn p20_width(text: *const u8, font: i32, style: u8) -> i32;
}
static XP_XTC_PHYSICAL: XtcPhysical = XtcPhysical {
    source_identity: |_| unsafe { p20_identity() },
};
const STR_PAGE_LOAD_ERROR: u16 = 1;
include!("kind.inc");
fn operation(_: &app::App, kind: Kind, value: u32, half: bool) {
    unsafe { p20_operation(kind as u8, value, half) }
}

pub mod app {
    pub mod reader_layout {
        use super::super::{p20_screen, scene, NativeLayout};
        pub fn chapters(out: &mut NativeLayout) {
            let mut screen = [0; 2];
            out.title_font = unsafe { p20_screen(screen.as_mut_ptr()) };
            out.screen = scene::Rect {
                x: 0,
                y: 0,
                w: screen[0],
                h: screen[1],
            };
        }
    }
    pub use super::Raw;
    use super::*;
    pub mod app_abi {
        #[repr(C)]
        #[derive(Clone, Copy)]
        pub struct Text {
            pub data: *const u8,
            pub len: usize,
        }
        impl Default for Text {
            fn default() -> Self {
                Self::from_bytes(b"")
            }
        }
        impl Text {
            pub const fn from_bytes(bytes: &[u8]) -> Self {
                Self {
                    data: bytes.as_ptr(),
                    len: bytes.len(),
                }
            }
            pub fn bytes<'a>(self) -> Option<&'a [u8]> {
                Some(unsafe { core::slice::from_raw_parts(self.data, self.len) })
            }
        }
    }
    pub mod abi {
        pub use super::app_abi::*;
        pub const MEMORY_DEFAULT: u8 = 0;
        pub enum StatusPhase {
            XtcCommit,
        }
        #[derive(Clone, Copy, Default)]
        pub struct XpEpubStatus {
            pub title: Text,
            pub book_progress: f32,
            pub page: i32,
        }
    }
    pub mod resources {
        use super::*;
        pub struct Buffer(ptr::NonNull<u8>, usize);
        impl Buffer {
            pub fn allocate(_: &'static Resources, domain: u8, bytes: usize) -> Option<Self> {
                assert!(domain == abi::MEMORY_DEFAULT);
                let data = unsafe { p20_allocate(bytes, true) };
                Some(Self(ptr::NonNull::new(data)?, bytes))
            }
            pub fn as_ptr(&self) -> *mut u8 {
                self.0.as_ptr()
            }
            pub fn len(&self) -> usize {
                self.1
            }
        }
        impl Drop for Buffer {
            fn drop(&mut self) {
                assert!(unsafe { p20_free(self.0.as_ptr()) })
            }
        }
    }
    pub mod text_paint {
        use crate::{page_render::direct::Target, scene::Command, ui_plan::Plan, Raw};
        pub unsafe fn draw(c: &Command, bytes: &[u8], t: &Target, cache: bool, plan: Raw) {
            extern "C" {
                fn p20_text(
                    c: &Command,
                    text: *const u8,
                    bytes: usize,
                    w: i32,
                    h: i32,
                    seed: *mut u32,
                ) -> bool;
            }
            assert!(cache);
            let clip = &t.glyphs.clip;
            let plan = &mut *plan.cast::<Plan>();
            let (w, h) = (clip.right - clip.left, clip.bottom - clip.top);
            plan.refused |= !p20_text(c, bytes.as_ptr(), bytes.len(), w, h, &mut plan.seed);
        }
    }
    pub mod scene {
        pub fn wire(scene: &crate::scene::Scene) -> crate::xp_ui::ffi::SceneView {
            crate::xp_ui::ffi::SceneView {
                commands: scene.commands.as_ptr(),
                count: scene.commands.len(),
            }
        }
        #[path = "WORK/list.rs"]
        pub mod list;
    }
    pub struct Epub {
        pub status_facts: fn(&mut xp_ui::reader::status::Facts, abi::StatusPhase),
        pub log: unsafe fn(u8, abi::Text, abi::Text),
    }
    impl Epub {
        pub unsafe fn log_line(&self, severity: u8, origin: abi::Text, text: abi::Text) {
            // SAFETY: the installed probe reads both borrowed spans synchronously.
            unsafe { (self.log)(severity, origin, text) }
        }
        pub fn sample_status_facts(
            &self,
            facts: &mut xp_ui::reader::status::Facts,
            phase: abi::StatusPhase,
        ) {
            (self.status_facts)(facts, phase)
        }
        pub unsafe fn font_release(&self, _: FontOwner) {
            note(c"fonts", 0)
        }
    }
    #[derive(Clone, Copy)]
    pub struct FontOwner;
    impl FontOwner {
        pub fn get(self) -> Raw {
            font_registry::owner().cast()
        }
    }
    pub struct Resources {
        pub font_owner: FontOwner,
        pub refresh: unsafe fn(u8),
    }
    impl Resources {
        pub unsafe fn translate(&self, id: u16) -> app_abi::Text {
            assert!(id == STR_PAGE_LOAD_ERROR);
            let label = p20_label();
            app_abi::Text {
                data: label,
                len: CStr::from_ptr(label.cast()).count_bytes(),
            }
        }
        pub unsafe fn text_width(&self, text: app_abi::Text, font: i32, style: u8) -> i32 {
            p20_width(text.data, font, style)
        }
        pub unsafe fn line_height(&self, font: i32) -> i32 {
            p20_line(font)
        }
    }
    unsafe impl Sync for Resources {}
    pub struct App {
        pub epub: &'static Epub,
        pub resources: &'static Resources,
    }
    pub fn app() -> Option<&'static App> {
        static RESOURCES: Resources = Resources {
            font_owner: FontOwner,
            refresh: |mode| unsafe {
                assert!(mode == scene_refresh());
                p20_operation(Kind::Display as u8, 0, false)
            },
        };
        static APP: App = App {
            epub: &Epub {
                // The page samples the clock and the battery when the transfer starts.
                status_facts: |facts, _| unsafe { facts.clock[0] = p20_clock() },
                log: |level, _, text| unsafe {
                    assert!(level == 1);
                    p20_error(text.data, text.len)
                },
            },
            resources: &RESOURCES,
        };
        Some(&APP)
    }
    fn scene_refresh() -> u8 {
        crate::scene::Refresh::Fast as u8
    }

    pub mod stable_owner {
        pub(crate) use crate::stable_owner::allocate;
    }
    #[path = "WORK/epub.rs"]
    pub mod epub;

    /// The renderer publishes a root, and the display drops a refused transfer.
    mod renderer {
        use super::{scene::list::Replay, Raw};
        extern "C" {
            fn p20_publish(owner: Raw, replay: Replay);
            fn p20_abandon();
        }
        #[no_mangle]
        unsafe extern "C" fn xp_native_replay_publish(owner: Raw, replay: Replay) {
            p20_publish(owner, replay)
        }
        #[no_mangle]
        unsafe extern "C" fn freeink_x3_abandon_band() {
            p20_abandon()
        }
    }
}

type Session = (Box<app::epub::xtc::Session>, Box<app::epub::xtc::Book>);
#[no_mangle]
unsafe extern "C" fn p20_open() -> *mut Session {
    Box::into_raw(Box::new(app::epub::xtc::Session::open(b"/books/a.xtc")))
}
#[no_mangle]
unsafe extern "C" fn p20_owner(s: &Session) -> Raw {
    s.0.owner()
}
#[no_mangle]
unsafe extern "C" fn p20_turn(s: &Session, index: u32, depth: u8, half: bool) -> i32 {
    s.0.turn(&s.1, index, depth, half)
}
#[no_mangle]
unsafe extern "C" fn p20_forget(s: &Session) {
    s.0.forget()
}
#[no_mangle]
unsafe extern "C" fn p20_close(raw: *mut Session) {
    drop(Box::from_raw(raw));
}
