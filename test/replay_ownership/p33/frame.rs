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
}
impl World {
    const NEW: Self = Self {
        list: 0x11,
        generation: 7,
        moves: false,
        band_path: true,
        inverted: false,
        uc8279: false,
        refuse_source: false,
        width: 792,
        source: ptr::null(),
        bands: 7,
        wrong: false,
        adopted: (ptr::null_mut(), ptr::null()),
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
mod xp_ui {
    pub mod scene {
        #[derive(Clone, Copy)]
        #[repr(u8)]
        pub enum Kind {
            Clear = 0,
            Text = 1,
        }
        #[derive(Clone, Copy)]
        pub enum Refresh {
            Fast = 3,
        }
        pub struct Command {
            pub kind: u8,
        }
        #[derive(Clone, Copy)]
        pub struct Rect {
            pub x: i16,
            pub y: i16,
            pub w: i16,
            pub h: i16,
        }
        pub struct Scene<'a> {
            pub commands: &'a [Command],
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
    pub struct Recorder;
    pub unsafe fn xp_ui_plan_replay(plan: *const Plan, band: &GlyphTarget) -> bool {
        let out = std::slice::from_raw_parts_mut(band.buffer, band.buffer_len as usize);
        assert_eq!(band.buffer_len as i32, band.rows * band.stride);
        for b in out {
            // The list clears its rows. A popup is drawn over them.
            *b = if (*plan).0 < 0x80 {
                (*plan).0 ^ (band.origin_y / 80) as u8
            } else {
                b.wrapping_mul(3) ^ (*plan).0
            };
        }
        true
    }
}
mod app {
    use crate::{event, world};
    pub struct App {
        pub epub: &'static Leaves,
        pub resources: &'static Resources,
    }
    pub struct Leaves;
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
    pub struct Resources {
        pub popup_facts: unsafe extern "C" fn(*mut popup::Facts),
        pub refresh: unsafe extern "C" fn(u8),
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
                        orientation: 0,
                        scanning: 0,
                        plane: 0,
                    },
                    fonts: std::ptr::null(),
                    native: 0x66 as Raw,
                    inverted: 0,
                }
            }
            pub mod layers;
            mod layered;
            mod progress;
            #[path = "tests.rs"]
            pub mod tests;
            mod record {
                use super::layers::{Plan as Recording, Refusal};
                use crate::{event, font_registry::Owner, page_render::direct::Target, ui_plan::*, world};
                impl Recording for Box<Plan> {
                    fn bytes(&self) -> usize {
                        16
                    }
                    fn signature(&self, seed: u32) -> u32 {
                        (seed ^ u32::from(self.0)).wrapping_mul(16777619)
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
                    _: &&crate::xp_ui::scene::Scene<'_>,
                    _: &Recorder,
                    _: usize,
                    _: fn(&[u8]),
                ) -> Result<Recorded, Refusal> {
                    Ok(Recorded {
                        plan: plan(world(|w| w.list))?,
                        generation: world(|w| w.generation),
                        partial: false,
                    })
                }
                pub unsafe fn measured<R>(_: *const Owner, font: i32, f: impl FnOnce() -> R) -> R {
                    assert_eq!(font, 12);
                    f()
                }
                pub unsafe fn popup(
                    page: &Target,
                    _: usize,
                    below: &Below<'_>,
                    captured: &mut u32,
                    _: &mut bool,
                    _: fn(&[u8]),
                    draw: &mut dyn FnMut(&mut Plan),
                ) -> Result<Box<Plan>, Refusal> {
                    assert_eq!((page.native as usize, below.font), (0x66, 12));
                    let header = below.header.unwrap().to_str().unwrap();
                    event(format_args!("over{} {header}", u8::from(below.keep_list)));
                    let mut plan = plan(0)?;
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

fn main() {
    app::scene::list::tests::run();
}
