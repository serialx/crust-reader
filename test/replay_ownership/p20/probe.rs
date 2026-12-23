//! Run the shipping XTC page and the same file over the Rust rows in one scripted world.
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
    fn p20_clock() -> u8;
    fn p20_inverted() -> bool;
    fn p20_geometry(out: *mut usize);
    fn p20_target(out: *mut c_void) -> bool;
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

#[path = "ROOT/rust/crates/xp-ui/src/scene.rs"]
pub mod scene;
pub mod xp_ui {
    pub use crate::scene;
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
}
pub mod xp_core {
    pub mod glyph {
        include!("glyph.inc");
    }
    pub mod book_io {
        pub mod xtc_reader {
            pub const MEMORY_ERROR: i32 = 8;
        }
    }
}
#[path = "ROOT/rust/crates/xp-ffi/src/display/source.rs"]
pub mod display_source;
pub mod list {
    include!("list.inc");
}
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
    p20_target(out.as_mut_ptr().cast()).then(|| out.assume_init())
}

/// A page of the book: its heap blocks, and pixels that depend on file, page and plane.
pub mod xtc_owner {
    pub mod resident {
        use crate::{app::Raw, home_books::Owner, mix, stable_owner, xp_core::glyph::GlyphTarget};
        pub struct Resident {
            content: u32,
            bytes: Vec<u8>,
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
        ) -> *mut Resident {
            crate::note(c"load", index as i32);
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
            stable_owner::allocate(|p: *mut Resident| p.write(Resident { content, bytes }))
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
static XP_XTC_PHYSICAL: XtcPhysical = XtcPhysical {
    source_identity: |_| unsafe { p20_identity() },
};
const STR_PAGE_LOAD_ERROR: u16 = 1;
include!("kind.inc");
fn operation(_: &app::App, kind: Kind, value: u32, half: bool) {
    unsafe { p20_operation(kind as u8, value, half) }
}

pub mod app {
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
    pub mod log {
        use super::*;
        pub fn message(_: &Epub, level: u8, tag: &[u8], text: core::fmt::Arguments) {
            struct Line([u8; 160], usize);
            impl Write for Line {
                fn write_str(&mut self, s: &str) -> core::fmt::Result {
                    self.0[self.1..][..s.len()].copy_from_slice(s.as_bytes());
                    self.1 += s.len();
                    Ok(())
                }
            }
            let mut line = Line([0; 160], 0);
            let _ = write!(line, "{}: {}", core::str::from_utf8(tag).unwrap(), text);
            note(CStr::from_bytes_until_nul(&line.0).unwrap(), level.into());
        }
    }
    pub mod scene {
        use super::*;
        include!("screen.inc");
        extern "C" {
            pub fn xp_native_simple_band_prepare(
                screen: SimpleScreen,
                value: *const u8,
                length: usize,
                scene: *const c_void,
                paint: *const c_void,
                operands: Raw,
            ) -> Raw;
            pub fn xp_native_simple_band_release(frame: Raw);
        }
    }
    pub struct Epub {
        pub status_facts: unsafe fn(&mut xp_ui::reader::status::Facts, abi::StatusPhase),
    }
    impl Epub {
        pub unsafe fn font_release(&self, _: Raw) {
            note(c"fonts", 0)
        }
    }
    pub struct Resources {
        pub font_owner: Raw,
        pub refresh: unsafe fn(u8),
    }
    impl Resources {
        pub unsafe fn translate(&self, id: u16) -> app_abi::Text {
            assert!(id == STR_PAGE_LOAD_ERROR);
            app_abi::Text {
                data: p20_label(),
                len: 0,
            }
        }
    }
    unsafe impl Sync for Resources {}
    pub struct App {
        pub epub: &'static Epub,
        pub resources: &'static Resources,
    }
    pub fn app() -> Option<&'static App> {
        static RESOURCES: Resources = Resources {
            font_owner: ptr::null_mut(),
            refresh: |mode| unsafe {
                assert!(mode == scene_refresh());
                p20_operation(Kind::Display as u8, 0, false)
            },
        };
        static APP: App = App {
            epub: &Epub {
                // The page samples the clock and the battery when the transfer starts.
                status_facts: |facts, _| unsafe { facts.clock[0] = p20_clock() },
            },
            resources: &RESOURCES,
        };
        Some(&APP)
    }
    fn scene_refresh() -> u8 {
        crate::scene::Refresh::Fast as u8
    }

    #[path = "ROOTED/shipping.rs"]
    pub mod shipping;
    #[path = "ROOTED/switched.rs"]
    pub mod switched;
}

/// The services that the switch binds to the resource table, the renderer and the list frame.
pub mod physical {
    use super::*;
    pub use crate::{
        display_source::{DisplayPlaneSource, DisplaySource},
        page_render::band_geometry::BandGeometry,
        xp_core::glyph::GlyphTarget,
    };
    use list::{Replay, Use};
    use xp_ui::boot::view::Layout;
    extern "C" {
        fn p20_page_target(out: *mut GlyphTarget);
        fn p20_source(source: *mut DisplaySource) -> bool;
        fn p20_abandon();
        fn p20_publish(owner: Raw, replay: Replay);
        fn p20_actions(
            owner: Raw,
            root: Replay,
            page: Replay,
            labels: Raw,
            remember: Raw,
            visit: Use,
            context: Raw,
            out: Raw,
            repeat: bool,
        ) -> bool;
        fn p20_screen(out: *mut i16, line: *mut i16) -> i32;
        fn p20_width(text: *const u8, font: i32, style: u8) -> i32;
        fn p20_list(
            commands: *const scene::Command,
            count: usize,
            label: *const u8,
            visit: Use,
            context: Raw,
            out: Raw,
        ) -> bool;
    }
    pub fn geometry() -> BandGeometry {
        BandGeometry::current()
    }
    pub unsafe fn target() -> GlyphTarget {
        let mut out = core::mem::MaybeUninit::uninit();
        p20_page_target(out.as_mut_ptr());
        out.assume_init()
    }
    pub unsafe fn inverted() -> bool {
        p20_inverted()
    }
    pub unsafe fn install(source: *mut DisplaySource) -> bool {
        p20_source(source)
    }
    pub unsafe fn detach() {
        p20_source(ptr::null_mut());
    }
    pub unsafe fn abandon() {
        p20_abandon()
    }
    pub unsafe fn refused() {
        note(c"XTR: Band refusal: source-install", 0)
    }
    pub unsafe fn publish(owner: Raw, replay: Replay) {
        p20_publish(owner, replay)
    }
    /// The entry that row 19 must supply. Here it is the shipping action layer.
    pub unsafe fn actions<L>(
        root: (Raw, Replay),
        page: Replay,
        labels: &L,
        remember: unsafe extern "C" fn(Raw, &L) -> bool,
        visit: Use,
        context: Raw,
        out: Raw,
        repeat: bool,
    ) -> bool {
        p20_actions(
            root.0,
            root.1,
            page,
            ptr::from_ref(labels).cast_mut().cast(),
            remember as Raw,
            visit,
            context,
            out,
            repeat,
        )
    }
    /// The public first field of DetachedRows. PresentationSource.h checks nothing here yet.
    pub unsafe fn allows_changed_source(out: Raw) -> bool {
        *out.cast::<bool>()
    }
    pub struct Strip(ptr::NonNull<u8>);
    impl Strip {
        pub unsafe fn new(bytes: usize) -> Option<Self> {
            ptr::NonNull::new(p20_allocate(bytes, true)).map(Self)
        }
        pub fn as_ptr(&self) -> *mut u8 {
            self.0.as_ptr()
        }
    }
    impl Drop for Strip {
        fn drop(&mut self) {
            assert!(unsafe { p20_free(self.0.as_ptr()) })
        }
    }
    pub unsafe fn label() -> *const u8 {
        p20_label()
    }
    pub unsafe fn error_layout(layout: &mut Layout) {
        let mut screen = [0; 2];
        layout.error_font = p20_screen(screen.as_mut_ptr(), &mut layout.line_height);
        (layout.screen.w, layout.screen.h) = screen.into();
    }
    pub unsafe fn text_width(text: *const u8, font: i32, style: u8) -> i32 {
        p20_width(text, font, style)
    }
    pub unsafe fn list_deliver(
        scene: &scene::Scene<'_>,
        label: *const u8,
        visit: Use,
        context: Raw,
        out: Raw,
    ) -> bool {
        let commands = scene.commands;
        p20_list(
            commands.as_ptr(),
            commands.len(),
            label,
            visit,
            context,
            out,
        )
    }
    pub unsafe fn list_present(scene: &scene::Scene<'_>, label: *const u8) -> bool {
        list_deliver(scene, label, None, ptr::null_mut(), ptr::null_mut())
    }
}

/// The scene builder that the native error page calls.
#[repr(C)]
struct Metrics {
    context: Raw,
    width: unsafe extern "C" fn(Raw, u32, i32, u8) -> i32,
}
#[no_mangle]
unsafe extern "C" fn p20_view(
    layout: &xp_ui::boot::view::Layout,
    metrics: &Metrics,
    commands: *mut scene::Command,
    capacity: usize,
) -> usize {
    let commands = core::slice::from_raw_parts_mut(commands, capacity);
    let mut arena = scene::Arena::new(commands, &mut [], &mut []).unwrap();
    let mut width = |h, f, s| (metrics.width)(metrics.context, h, f, s);
    if xp_ui::boot::view::view(&mut arena, layout, &mut width).is_err() {
        return 0;
    }
    arena
        .finish(scene::Refresh::Fast, 1)
        .map_or(0, |scene| scene.commands.len())
}

macro_rules! sessions {
    ($($name:ident $module:ident),*) => {
        enum Session { $($name(Box<app::$module::xtc::Session>, Box<app::$module::xtc::Book>)),* }
        #[no_mangle]
        unsafe extern "C" fn p20_open(switched: bool) -> Raw {
            let mut all = [$({
                fn open() -> Session {
                    let (session, book) = app::$module::xtc::Session::open(b"/books/a.xtc");
                    Session::$name(session, book)
                }
                open as fn() -> Session
            }),*].into_iter();
            Box::into_raw(Box::new(all.nth(switched.into()).unwrap()())).cast()
        }
        #[no_mangle]
        unsafe extern "C" fn p20_owner(raw: Raw) -> Raw {
            match &*raw.cast::<Session>() { $(Session::$name(s, _) => s.owner()),* }
        }
        #[no_mangle]
        unsafe extern "C" fn p20_turn(raw: Raw, index: u32, depth: u8, half: bool) -> i32 {
            match &*raw.cast::<Session>() { $(Session::$name(s, b) => s.turn(b, index, depth, half)),* }
        }
        #[no_mangle]
        unsafe extern "C" fn p20_forget(raw: Raw) {
            match &*raw.cast::<Session>() { $(Session::$name(s, _) => s.forget()),* }
        }
    };
}
sessions!(Shipping shipping, Switched switched);
#[no_mangle]
unsafe extern "C" fn p20_close(raw: Raw) {
    drop(Box::from_raw(raw.cast::<Session>()));
}
