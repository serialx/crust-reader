//! The shipping layered.rs and layers.rs with doubles for fonts, plans, leaves and panel.
//! It checks the blocks, the reason of each refusal, the loan of the panel, the visitor
//! and the frozen picture. The list module below stands for ../../list.rs.
#![allow(dead_code)]
use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::{Cell, RefCell};
use std::ffi::c_void;
use std::ptr;

thread_local! {
    static COUNTING: Cell<bool> = const { Cell::new(false) };
    static LIVE: Cell<i32> = const { Cell::new(0) };
    // Blocks until the refused one. Zero refuses none.
    static DENY: Cell<usize> = const { Cell::new(0) };
    // What a plan reads after it was recorded.
    static SAMPLE: Cell<u8> = const { Cell::new(0) };
    static EVENTS: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
    static WORLD: RefCell<World> = const { RefCell::new(World::NEW) };
}
struct Heap;
unsafe impl GlobalAlloc for Heap {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        if COUNTING.get() {
            let left = DENY.get();
            DENY.set(left.saturating_sub(1));
            if left == 1 {
                return ptr::null_mut();
            }
            LIVE.set(LIVE.get() + 1);
        }
        System.alloc(layout)
    }
    unsafe fn dealloc(&self, at: *mut u8, layout: Layout) {
        if COUNTING.get() {
            LIVE.set(LIVE.get() - 1);
        }
        System.dealloc(at, layout)
    }
}
#[global_allocator]
static HEAP: Heap = Heap;

/// Run test code whose blocks do not count.
fn outside<R>(f: impl FnOnce() -> R) -> R {
    let counting = COUNTING.replace(false);
    let out = f();
    COUNTING.set(counting);
    out
}
fn event(text: impl std::fmt::Display) {
    outside(|| EVENTS.with_borrow_mut(|e| e.push(text.to_string())));
}
fn world<R>(f: impl FnOnce(&mut World) -> R) -> R {
    WORLD.with_borrow_mut(f)
}

#[derive(Clone, Copy)]
struct World {
    list: u8,
    generation: u32,
    /// The font table moves while the panel takes the source.
    moves: bool,
    move_during_record: bool,
    band_path: bool,
    inverted: bool,
    uc8279: bool,
    refuse_source: bool,
    width: i32,
    source: *const display_source::DisplayHomeSource,
    /// Bands that the refresh reads. The size of the last one can be wrong.
    bands: usize,
    wrong: bool,
    adopted: (*mut c_void, *const app::scene::list::Operations),
    orientation: u8,
    budget: usize,
}
impl World {
    const NEW: Self = Self {
        list: 0x11,
        generation: 7,
        moves: false,
        move_during_record: false,
        band_path: true,
        inverted: false,
        uc8279: false,
        refuse_source: false,
        width: 792,
        source: ptr::null(),
        bands: 7,
        wrong: false,
        adopted: (ptr::null_mut(), ptr::null()),
        orientation: 0,
        budget: 0,
    };
}

/// What refreshDisplay reads from the installed source.
fn refresh(kind: &str) {
    let w = world(|w| *w);
    let source = unsafe { &(*w.source).source };
    let window = source.struct_size as usize == size_of::<display_source::DisplayHomeSource>();
    event(format_args!("refresh {kind} window{}", u8::from(window)));
    for i in 0..w.bands {
        let y = 480 - 80 * i;
        let rows = if y == 480 { 48 } else { 80 };
        let y = if w.wrong { 1000 } else { y };
        let paint = source.paint.unwrap();
        if unsafe { paint(source.ctx, source.scratch, y as u16, rows) } != 0 {
            event("aborted");
            return;
        }
    }
}

mod xp_core {
    pub mod glyph {
        pub struct Clip {
            pub left: i32,
            pub top: i32,
            pub right: i32,
            pub bottom: i32,
        }
        pub struct GlyphTarget {
            pub buffer: *mut u8,
            pub buffer_len: u32,
            pub origin_y: i32,
            pub rows: i32,
            pub strip: u8,
            pub width: i32,
            pub height: i32,
            pub stride: i32,
            pub orientation: u8,
            pub scanning: u8,
            pub plane: u8,
        }
    }
}
use xp_ui::{network, scene, theme};
mod wifi {
    pub fn signal_strength(_: i32) -> u8 {
        unreachable!()
    }
}
mod xp_ui {
    pub mod scene;
    pub mod theme;
    pub mod header;
    pub mod network {
        use crate::wifi;
        pub mod wifi_resources;
    }
    // Observe the two borrowed operands at the new Rust boundary. The pixel
    // suite separately runs the real fitter with the native font engine.
    pub mod caption {
        use super::{scene::Rect, theme::Theme};
        pub struct Caption {
            pub rect: Rect,
            pub theme: Theme,
            pub screen_width: i16,
        }
        impl Caption {
            pub fn paint(
                &self,
                left: &[u8],
                right: Option<&[u8]>,
                help: bool,
                _: impl Fn(i32, &[u8]) -> i32,
                _: impl FnMut(i32, i32, i16, i16, &[u8], &[u8]),
                _: impl FnOnce(Rect),
            ) -> Result<(), ()> {
                fn label(bytes: &[u8]) -> &str {
                    std::ffi::CStr::from_bytes_with_nul(bytes)
                        .unwrap()
                        .to_str()
                        .unwrap()
                }
                let trailing = right.map_or("-", label);
                crate::event(format_args!(
                    "caption {} {trailing} help{}",
                    label(left),
                    u8::from(help)
                ));
                Ok(())
            }
        }
    }
}
mod display_source {
    include!("display_source.rs");
}
mod font_registry {
    pub struct Owner;
}
mod page_render {
    pub mod direct {
        pub struct Target {
            pub glyphs: crate::xp_core::glyph::GlyphTarget,
            pub fonts: *const crate::font_registry::Owner,
            pub native: *mut std::ffi::c_void,
            pub inverted: u8,
        }
    }
}
mod ui_plan {
    use crate::xp_core::glyph::GlyphTarget;
    /// A plan inks its rows with one byte.
    pub struct Plan(pub u8);
    pub struct Recorder {
        pub context: *mut std::ffi::c_void,
        pub valid: Option<unsafe extern "C" fn(*mut std::ffi::c_void, u32, u32) -> bool>,
        pub resource: Option<
            unsafe extern "C" fn(
                *mut std::ffi::c_void,
                *mut Plan,
                &crate::xp_ui::scene::Command,
                crate::xp_ui::scene::Rect,
                *const u8,
                usize,
            ) -> bool,
        >,
        pub preview: *mut std::ffi::c_void,
    }
    pub struct Image {
        pub bits: *const u8,
        pub rect: crate::xp_ui::scene::Rect,
        pub width: u16,
        pub height: u16,
        pub mode: u8,
        pub rotation: u8,
        pub flags: u8,
    }
    pub unsafe fn xp_ui_plan_ready(_: &Plan) -> bool {
        true
    }
    pub unsafe fn xp_ui_plan_image(
        _: &mut Plan,
        i: &Image,
        clip: crate::xp_core::glyph::Clip,
        turn: u8,
        borrow: bool,
    ) {
        let clip = [clip.left, clip.top, clip.right, clip.bottom];
        crate::event(format_args!(
            "image{} mode{} flags{} {clip:?} turn{turn} {}",
            i.width,
            i.mode,
            i.flags,
            if borrow { "flash" } else { "copy" }
        ));
    }
    pub unsafe fn xp_ui_plan_replay(plan: *const Plan, band: &GlyphTarget) -> bool {
        let out = std::slice::from_raw_parts_mut(band.buffer, band.buffer_len as usize);
        assert_eq!(band.buffer_len as i32, band.rows * band.stride);
        for b in out {
            // The list clears its rows. A popup is drawn over them.
            *b = if (*plan).0 < 0x80 {
                (*plan).0 ^ crate::SAMPLE.get() ^ (band.origin_y / 80) as u8
            } else {
                b.wrapping_mul(3) ^ (*plan).0
            };
        }
        true
    }
}
// No SD font is installed in the replay fixture.
mod font_sd {
    pub struct Control;
    pub fn control(_: *const ()) -> Control {
        Control
    }
    impl Control {
        pub fn face(&self, _: i32) -> Option<()> {
            None
        }
    }
}
mod app {
    use crate::{event, world};
    pub struct App {
        pub epub: &'static Leaves,
        pub resources: &'static Resources,
    }
    pub struct Leaves {
        pub render_orientation: unsafe extern "C" fn(u8),
    }
    pub fn app() -> Option<&'static App> {
        Some(&scene::list::tests::APP)
    }
    pub mod abi {
        #[derive(Clone, Copy)]
        pub struct Text {
            pub data: *const u8,
            pub len: usize,
        }
        impl Text {
            pub fn from_terminated(bytes: &[u8]) -> Self {
                Self::from_bytes(bytes.strip_suffix(&[0]).unwrap())
            }
            pub fn from_bytes(bytes: &[u8]) -> Self {
                Self { data: bytes.as_ptr(), len: bytes.len() }
            }
            pub unsafe fn text(&self) -> std::borrow::Cow<'_, str> {
                String::from_utf8_lossy(std::slice::from_raw_parts(self.data, self.len))
            }
        }
    }
    pub mod hints {
        pub unsafe fn paint_ordered(
            _: &crate::app::Resources,
            labels: &[crate::app::abi::Text],
            clip: Option<crate::xp_ui::scene::Rect>,
            mapped: bool,
        ) {
            assert!(clip.is_none());
            crate::outside(|| {
                let labels: Vec<_> = labels.iter().map(|l| l.text()).collect();
                crate::event(format_args!("footer {} mapped{}", labels.join(","), u8::from(mapped)));
            });
        }
    }
    impl Leaves {
        pub fn source(&self, source: *mut std::ffi::c_void) -> bool {
            event(if source.is_null() { "detach" } else { "install" });
            world(|w| {
                w.source = if w.refuse_source { std::ptr::null() } else { source.cast() };
                if w.moves {
                    w.generation += 1;
                }
                !w.refuse_source
            })
        }
    }
    pub struct FontOwner;
    impl FontOwner {
        pub fn get(&self) -> *const () {
            core::ptr::null()
        }
    }
    pub struct Resources {
        pub font_owner: FontOwner,
        pub popup_facts: unsafe extern "C" fn(*mut popup::Facts),
        pub refresh: unsafe extern "C" fn(u8),
    }
    impl Resources {
        pub fn text_width(&self, _: abi::Text, _: i32, _: u8) -> i32 {
            unreachable!()
        }
    }
    pub mod wifi {
        pub mod paint {
            pub fn underline(_: crate::xp_ui::scene::Rect) -> crate::xp_ui::scene::Command {
                unreachable!()
            }
        }
    }
    pub mod library_list {
        pub mod session {
            #[derive(Default)]
            pub struct Control { pub rect: crate::scene::Rect, pub action: u8 }
            pub struct HeaderHits {
                pub controls: [Control; 3],
                pub count: u8,
                pub scratch: std::mem::MaybeUninit<[usize;96]>,
            }
        }
    }
    pub mod stable_owner {
        pub unsafe fn allocate<T>(initialize: impl FnOnce(*mut T)) -> Option<Box<T>> {
            let at = std::alloc::alloc(std::alloc::Layout::new::<T>()).cast::<T>();
            if at.is_null() {
                return None;
            }
            initialize(at);
            Some(Box::from_raw(at))
        }
    }
    pub mod text_paint {
        pub struct Facts {
            pub flash: unsafe extern "C" fn(*const u8) -> bool,
        }
        unsafe extern "C" fn flash(text: *const u8) -> bool {
            *text != b'R'
        }
        pub unsafe fn paint(
            command: &crate::xp_ui::scene::Command,
            _: crate::xp_ui::scene::Rect,
            text: crate::app::abi::Text,
        ) {
            crate::outside(|| crate::event(format_args!("text{} {}", command.resource, text.text())));
        }
        pub static XP_APP_TEXT_FACTS: Facts = Facts { flash };
    }
    pub mod column_damage {
        pub struct History;
        #[derive(Default)]
        pub struct Window {
            pub previous: u32,
            pub current: u32,
            pub first: u16,
            pub end: u16,
        }
        pub unsafe fn xp_app_column_damage(
            history: Option<&mut History>,
            screen: u8,
            plan: Option<&crate::ui_plan::Plan>,
            _: u32,
            out: &mut Window,
        ) {
            crate::event(format_args!("window{screen} own{}", u8::from(history.is_some())));
            if plan.is_none() {
                return;
            }
            *out = Window { previous: 1, current: 2, first: 0, end: 9 };
        }
    }
    pub mod popup {
        pub struct Bounds {
            pub x: i32,
            pub y: i32,
            pub w: i32,
            pub h: i32,
        }
        #[derive(Default)]
        pub struct Facts;
        pub unsafe fn label_bounds(_: &Facts, _: &[u8]) -> Bounds {
            Bounds { x: 1, y: 2, w: 3, h: 4 }
        }
        pub unsafe fn record_label(
            _: &Facts,
            _: Bounds,
            text: &[u8],
            percent: Option<u8>,
            plan: &mut crate::ui_plan::Plan,
        ) {
            plan.0 = 0x80 | text[0] ^ percent.map_or(0, |p| p + 1);
        }
    }
    pub mod epub {
        pub mod children {
            pub mod list {
                #[repr(C)]
                #[derive(Clone, Copy, Default, Debug, PartialEq)]
                pub struct HeaderSample {
                    pub percentage: u16,
                    pub charging: u8,
                    pub clock: [u8; 10],
                }
            }
        }
        pub mod band_geometry {
            pub struct BandGeometry {
                pub width: usize,
                pub height: usize,
                pub stride: usize,
            }
            impl BandGeometry {
                pub fn current() -> Self {
                    Self { width: 792, height: 528, stride: 99 }
                }
                pub fn first(&self) -> usize {
                    480
                }
            }
        }
        pub mod book_owner {
            pub mod log {
                pub fn with_tail(
                    _: &crate::app::Leaves,
                    _: u8,
                    _: &[u8],
                    text: std::fmt::Arguments<'_>,
                    _: &[&[u8]],
                ) {
                    crate::event(text);
                }
            }
        }
        pub mod display {
            pub enum Query {
                IsUc8279,
                DirectToolbar,
                Inverted,
                UsesBandPath,
            }
            pub trait Physical {
                fn query(&self, query: Query) -> u8;
            }
            impl Physical for crate::app::Leaves {
                fn query(&self, query: Query) -> u8 {
                    crate::world(|w| match query {
                        Query::IsUc8279 => w.uc8279,
                        Query::DirectToolbar => !w.uc8279,
                        Query::Inverted => w.inverted,
                        Query::UsesBandPath => w.band_path,
                    })
                    .into()
                }
            }
        }
        pub mod option_popup {
            pub mod layer {
                use crate::{app::scene::list::layers, ui_plan::Plan};
                type Raw = *const std::ffi::c_void;
                pub fn ui_font() -> i32 {
                    12
                }
                pub unsafe fn live(_: &crate::app::Resources, plan: &mut Plan, w: Raw, n: i32) {
                    plan.0 = 0x80 | *w.cast::<u8>() ^ n as u8;
                }
                pub unsafe fn reader(r: &crate::app::Resources, plan: &mut Plan, w: Raw, n: i32) {
                    live(r, plan, w, n);
                }
                /// The copy gives the same picture as the live widget.
                pub unsafe fn saved(r: &crate::app::Resources, plan: &mut Plan, w: Raw, n: i32, footer: bool) {
                    assert!(footer);
                    crate::event("saved");
                    live(r, plan, w, n);
                }
                pub unsafe fn publish(_: Raw) {
                    crate::event("geometry");
                }
                pub struct Copy(Box<u8>);
                impl Copy {
                    pub unsafe fn of(w: Raw) -> Option<Self> {
                        let copy = *w.cast::<u8>();
                        crate::app::stable_owner::allocate(|p| *p = copy).map(Self)
                    }
                }
                impl layers::Saved for Copy {
                    fn raw(&self) -> Raw {
                        (&raw const *self.0).cast()
                    }
                }
            }
        }
    }
    pub mod scene {
        pub fn shape(c: &crate::xp_ui::scene::Command) {
            assert!(c.rect.w > 0 && c.rect.h > 0);
        }
        pub fn wire<'a>(scene: &'a crate::xp_ui::scene::Scene<'a>) -> &'a crate::xp_ui::scene::Scene<'a> {
            scene
        }
        pub mod list {
            use crate::{event, page_render::direct::Target, world, xp_core::glyph::GlyphTarget};
            use std::ffi::c_void;
            type Raw = *mut c_void;
            pub type Use = Option<unsafe extern "C" fn(Raw, *mut Rows)>;
            pub struct Rows {
                pub owner: Raw,
                pub paint: unsafe extern "C" fn(Raw, *mut u8, i32, i32) -> bool,
                pub popup: Option<unsafe extern "C" fn(Raw, *const c_void) -> bool>,
                pub scratch: *mut u8,
            }
            pub struct Operations {
                pub band: unsafe extern "C" fn(Raw, i32, i32) -> *const u8,
                pub release: unsafe extern "C" fn(Raw),
                pub prepare: Option<unsafe extern "C" fn(Raw) -> bool>,
                pub release_pixels: Option<unsafe extern "C" fn(Raw)>,
                pub scratch: Option<unsafe extern "C" fn(Raw) -> *mut u8>,
                pub bytes: Option<unsafe extern "C" fn(Raw) -> usize>,
                pub all_prepared: bool,
            }
            unsafe fn freeink_x3_abandon_band() {
                event("abandon");
            }
            unsafe fn xp_native_source_publish(source: *const c_void) {
                event(format_args!("publish{}", source as usize));
            }
            unsafe fn xp_native_splash_adopt(out: Raw, frame: Raw, operations: *const Operations) {
                assert_eq!(out as usize, 0x55);
                world(|w| w.adopted = (frame, operations));
            }
            unsafe fn log_failure(_: &[u8]) {}
            unsafe fn target() -> Target {
                Target {
                    glyphs: GlyphTarget {
                        buffer: std::ptr::null_mut(),
                        buffer_len: 0,
                        origin_y: 0,
                        rows: 0,
                        strip: 0,
                        width: world(|w| w.width),
                        height: 528,
                        stride: 99,
                        orientation: world(|w| w.orientation),
                        scanning: 0,
                        plane: 0,
                    },
                    fonts: std::ptr::null(),
                    native: 0x66 as Raw,
                    inverted: 0,
                }
            }
            pub mod layers;
            pub mod layered;
            pub mod leaves;
            pub mod sleep_copy;
            mod progress;
            #[path = "tests.rs"]
            pub mod tests;
            mod record {
                use super::layers::{Plan as Recording, Refusal};
                use crate::{
                    event, font_registry::Owner, page_render::direct::Target, ui_plan::*, world,
                    xp_core::glyph::GlyphTarget,
                };
                impl Recording for Box<Plan> {
                    fn bytes(&self) -> usize {
                        16
                    }
                    fn signature(&self, seed: u32) -> u32 {
                        (seed ^ u32::from(self.0 ^ crate::SAMPLE.get())).wrapping_mul(16777619)
                    }
                }
                pub struct Recorded {
                    pub plan: Box<Plan>,
                    pub generation: u32,
                    pub partial: bool,
                }
                pub struct Below<'a> {
                    pub font: i32,
                    pub keep_list: bool,
                    pub header: Option<&'a std::ffi::CStr>,
                }
                fn plan(ink: u8) -> Result<Box<Plan>, Refusal> {
                    unsafe { crate::app::stable_owner::allocate(|p: *mut Plan| p.write(Plan(ink))) }
                        .ok_or(Refusal::Memory)
                }
                pub unsafe fn generation(_: *const Owner) -> u32 {
                    world(|w| w.generation)
                }
                pub unsafe fn list(
                    _: &Target,
                    scene: &&crate::xp_ui::scene::Scene<'_>,
                    recorder: &Recorder,
                    budget: usize,
                    _: fn(&[u8]),
                ) -> Result<Recorded, Refusal> {
                    world(|w| w.budget = budget);
                    let captured = world(|w| w.generation);
                    let mut plan = plan(world(|w| w.list))?;
                    if let (Some(valid), Some(paint)) = (recorder.valid, recorder.resource) {
                        for c in scene.commands.iter().filter(|c| c.resource != 0) {
                            assert!(valid(recorder.context, c.resource, 1));
                            assert!(!valid(recorder.context, c.resource, 2));
                            let clip = crate::xp_ui::scene::Rect { x: 0, y: 0, w: 528, h: 792 };
                            if !paint(recorder.context, &mut *plan, c, clip, std::ptr::null(), 0) {
                                return Err(Refusal::Memory);
                            }
                        }
                    }
                    // The refusal returned by record::list on an unstable font scan.
                    if captured != world(|w| w.generation) {
                        return Err(Refusal::Stale);
                    }
                    Ok(Recorded {
                        plan,
                        generation: world(|w| w.generation),
                        partial: false,
                    })
                }
                pub unsafe fn measured<R>(_: *const Owner, font: i32, f: impl FnOnce() -> R) -> R {
                    assert_eq!(font, 12);
                    f()
                }
                pub unsafe fn create(target: &GlyphTarget, _: usize) -> Option<Box<Plan>> {
                    assert_eq!(target.width, world(|w| w.width));
                    plan(0).ok()
                }
                pub unsafe fn layer(
                    _: *const Owner,
                    plan: Option<Box<Plan>>,
                    below: &Below<'_>,
                    captured: &mut u32,
                    _: &mut bool,
                    _: fn(&[u8]),
                    draw: &mut dyn FnMut(&mut Plan),
                ) -> Result<Box<Plan>, Refusal> {
                    assert_eq!(below.font, 12);
                    let header = below.header.unwrap().to_str().unwrap();
                    event(format_args!("over{} {header}", u8::from(below.keep_list)));
                    let mut plan = plan.ok_or(Refusal::Memory)?;
                    draw(&mut plan);
                    // The binding of the popup moves the font table.
                    *captured = world(|w| {
                        w.generation += 1;
                        w.generation
                    });
                    Ok(plan)
                }
            }
        }
    }
}

/// The renderer and the theme behind ListLeaves.cpp.
mod native {
    use crate::{app::epub::children::list::HeaderSample, event};
    use std::ffi::{c_char, c_void, CStr};
    use crate::xp_ui::{header::passive::Measured, scene::Rect};
    #[no_mangle]
    unsafe extern "C" fn xp_native_list_scope_begin(_: *mut c_void, plan: *mut c_void, clip: *const [i16; 4]) {
        assert!(!plan.is_null());
        event(if clip.is_null() { "scope" } else { "clipped scope" });
    }
    #[no_mangle]
    unsafe extern "C" fn xp_native_list_scope_end(_: *mut c_void) {
        event("end");
    }
    #[no_mangle]
    unsafe extern "C" fn xp_native_list_status(out: *mut HeaderSample) {
        event("status");
        (*out).percentage = 77;
    }
    #[no_mangle]
    extern "C" fn xp_native_list_style(width: &mut i16) -> u8 {
        *width = 528;
        0
    }
    #[no_mangle]
    unsafe extern "C" fn xp_native_header_measure(
        facts: &mut Measured, title: *const c_char, trailing: *const c_char, percent: *const c_char,
        _: *const c_char, theme_rect: bool, _: Rect,
    ) {
        assert_eq!(theme_rect, !trailing.is_null());
        assert_eq!(CStr::from_ptr(title).to_bytes(), b"Red");
        if !trailing.is_null() {
            assert_eq!(CStr::from_ptr(trailing).to_bytes(), b"RAM");
            facts.trailing_width = 30;
        }
        event(format_args!("header {}", CStr::from_ptr(percent).to_str().unwrap()));
        facts.rect = Rect {x:0,y:0,w:528,h:84};
        facts.line = 20;
        facts.label_line = 16;
        facts.touch = true;
    }
    pub fn xp_native_header_actions(back: Rect, search: Rect, refresh: Rect, library: bool, record: bool) {
        if library {
            assert!(search.w > 0);
            event(if record { "search image" } else { "search shapes" });
            crate::world(|w| {
                if w.move_during_record {
                    w.generation += 1;
                }
            });
            return;
        }
        assert!(!record && refresh.w == 0);
        assert!(back.w > 0 && search.w == 0);
    }
}

fn main() {
    app::scene::list::tests::run();
}
