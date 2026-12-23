//! The panel, the page, the native list and the renderer are doubles. The update is the live one.
#![allow(dead_code)]
extern crate self as xp_core;

use std::{
    alloc::{GlobalAlloc, Layout, System},
    cell::{Cell, RefCell},
    ffi::c_void,
    ptr::{self, NonNull},
    sync::atomic::{AtomicIsize, AtomicU32, Ordering},
};

type Raw = *mut c_void;

struct Heap;
static LIVE: AtomicIsize = AtomicIsize::new(0);
unsafe impl GlobalAlloc for Heap {
    unsafe fn alloc(&self, layout: Layout) -> Raw8 {
        LIVE.fetch_add(1, Ordering::Relaxed);
        System.alloc(layout)
    }
    unsafe fn dealloc(&self, at: Raw8, layout: Layout) {
        LIVE.fetch_sub(1, Ordering::Relaxed);
        // A freed update must not look alive.
        at.write_bytes(0xa5, layout.size());
        System.dealloc(at, layout);
    }
}
type Raw8 = *mut u8;
#[global_allocator]
static HEAP: Heap = Heap;

#[derive(Default)]
struct World {
    log: RefCell<String>,
    installed: Cell<*mut display_source::DisplaySource>,
    baseline: Cell<*mut Baseline>,
    recorded: Cell<*const c_void>,
    inverted: Cell<bool>,
    orientation: Cell<u8>,
    refuse_install: Cell<bool>,
    refuse_defer: Cell<bool>,
    refuse_list: Cell<bool>,
    refuse_strip: Cell<bool>,
    move_fonts: Cell<bool>,
    no_window: Cell<bool>,
    list_bands: Cell<u32>,
}
#[repr(C)]
struct Baseline {
    release: unsafe extern "C" fn(*mut Baseline),
    transfer: Raw,
}
thread_local!(static WORLD: World = World::default());
fn world<T>(f: impl FnOnce(&World) -> T) -> T {
    WORLD.with(f)
}
fn note(event: &str) {
    world(|w| {
        let mut log = w.log.borrow_mut();
        if !log.is_empty() {
            log.push(' ');
        }
        log.push_str(event);
    });
}
fn events() -> String {
    world(|w| std::mem::take(&mut *w.log.borrow_mut()))
}
static GENERATION: AtomicU32 = AtomicU32::new(1);

mod glyph {
    #[repr(C)]
    #[derive(Clone, Copy)]
    pub struct GlyphTarget {
        pub height: i32,
        pub orientation: u8,
    }
}
mod display_source {
    pub type Paint = unsafe extern "C" fn(*mut std::ffi::c_void, *mut u8, u16, u16) -> u32;
    #[repr(C)]
    pub struct DisplaySource {
        pub struct_size: u32,
        pub ctx: *mut std::ffi::c_void,
        pub scratch: *mut u8,
        pub capacity: u32,
        pub rows: u16,
        pub width: u16,
        pub paint: Option<Paint>,
    }
    #[repr(C)]
    pub struct DisplayHomeSource {
        pub source: DisplaySource,
        pub previous: u32,
        pub current: u32,
        pub first: u16,
        pub end: u16,
    }
}
mod font_registry {
    pub struct Registry {
        pub generation: *const std::sync::atomic::AtomicU32,
    }
    pub struct Owner {
        pub registry: Registry,
    }
}
mod app {
    use super::*;
    pub mod epub {
        use super::*;
        pub struct EpubSession;
        pub mod abi {
            pub struct XpEpubLeaves;
        }
        pub mod band_geometry {
            pub struct BandGeometry {
                pub width: usize,
                pub height: usize,
                pub stride: usize,
            }
            impl BandGeometry {
                pub fn current() -> Self {
                    Self {
                        width: 792,
                        height: 528,
                        stride: 99,
                    }
                }
                pub fn first(&self) -> usize {
                    480
                }
                pub fn first_rows(&self) -> usize {
                    48
                }
            }
        }
        pub mod book_owner {
            pub mod log {
                pub unsafe fn message(
                    _: &super::super::abi::XpEpubLeaves,
                    level: u8,
                    tag: &[u8],
                    text: std::fmt::Arguments<'_>,
                ) {
                    assert!(level == 2 && tag == b"FBF");
                    crate::note(&format!("\"{text}\""));
                }
            }
        }
        pub mod option_popup {
            pub mod dialog {
                pub unsafe fn publish(_: *mut std::ffi::c_void) {
                    crate::note("geometry");
                }
            }
        }
        pub mod render_resources {
            pub mod physical {
                pub enum Query {
                    Inverted,
                }
                pub trait Physical {
                    fn query(&self, query: Query) -> u32;
                    fn source(&self, source: *mut crate::display_source::DisplaySource) -> bool;
                }
                impl Physical for super::super::abi::XpEpubLeaves {
                    fn query(&self, _: Query) -> u32 {
                        crate::world(|w| w.inverted.get().into())
                    }
                    fn source(&self, source: *mut crate::display_source::DisplaySource) -> bool {
                        unsafe { crate::panel_source(source) }
                    }
                }
            }
            pub mod renderer {
                pub struct FrozenPage(pub std::cell::Cell<u32>, pub u8);
                impl FrozenPage {
                    pub unsafe fn paint(&self, out: *mut u8, first: u16, rows: u16) -> bool {
                        assert!(self.0.get() != 0);
                        for y in 0..usize::from(rows) {
                            let ink = self.1 ^ (usize::from(first) + y) as u8;
                            out.add(y * 99).write_bytes(ink, 99);
                        }
                        true
                    }
                }
            }
        }
        pub mod render {
            use super::render_resources::renderer::FrozenPage;
            pub unsafe fn xp_epub_release_page(page: *mut FrozenPage) {
                crate::note("page-");
                let count = &(*page).0;
                count.set(count.get() - 1);
            }
            pub unsafe fn xp_native_reader_source(raw: *mut std::ffi::c_void, op: u8) -> bool {
                assert_eq!(op, 5);
                raw.cast::<*mut crate::Baseline>()
                    .write(crate::world(|w| w.baseline.get()));
                true
            }
            pub mod pages {
                use super::super::EpubSession;
                use super::FrozenPage;
                use std::{cell::Cell, ptr::NonNull};
                pub const ROWS: usize = 80;
                pub struct OpenPage(Cell<bool>);
                impl OpenPage {
                    pub const fn new() -> Self {
                        Self(Cell::new(false))
                    }
                    pub unsafe fn record(&self, _: &EpubSession, _: NonNull<FrozenPage>) {
                        crate::note("open");
                        self.0.set(true);
                    }
                }
                impl Drop for OpenPage {
                    fn drop(&mut self) {
                        if self.0.get() {
                            crate::note("close");
                        }
                    }
                }
                pub struct Strip(Box<[std::cell::UnsafeCell<u8>]>);
                impl Strip {
                    pub fn new() -> Option<Self> {
                        if crate::world(|w| w.refuse_strip.get()) {
                            return None;
                        }
                        Some(Self((0..80 * 99).map(|_| 0.into()).collect()))
                    }
                    pub fn pixels(&self) -> *mut u8 {
                        self.0.as_ptr().cast_mut().cast()
                    }
                }
                impl Drop for Strip {
                    fn drop(&mut self) {
                        crate::note("strip-");
                    }
                }
            }
        }
        pub mod toolbar_bands {
            use super::render_resources::renderer::FrozenPage;
            use super::*;
            pub type Replay = usize;
            pub mod recipe {
                pub struct Ptr(pub *mut std::ffi::c_void);
                impl Ptr {
                    pub fn get(&self) -> *mut std::ffi::c_void {
                        self.0
                    }
                }
                #[repr(C)]
                pub struct Source {
                    pub owner: Ptr,
                    pub replay: usize,
                }
                #[repr(C)]
                pub struct Receipt {
                    pub source: Source,
                    pub reader: *mut std::ffi::c_void,
                }
                impl Receipt {
                    pub fn reader(&self) -> *const std::ffi::c_void {
                        self.reader
                    }
                }
            }
            pub mod list {
                use super::super::EpubSession;
                #[repr(C)]
                pub struct Receipt {
                    pub source: super::recipe::Source,
                    pub pad: [usize; 9],
                    pub reader: *const EpubSession,
                }
                impl Receipt {
                    pub fn reader(&self) -> *const EpubSession {
                        self.reader
                    }
                }
            }
            pub mod direct {
                use super::*;
                pub struct Plan(pub u8);
                impl Drop for Plan {
                    fn drop(&mut self) {
                        crate::note("plan-");
                    }
                }
                pub struct Layers {
                    pub page: *mut FrozenPage,
                    pub overlay: Option<Box<Plan>>,
                }
                pub struct Target {
                    pub glyphs: crate::glyph::GlyphTarget,
                }
                pub unsafe fn orientation() -> u8 {
                    world(|w| w.orientation.get())
                }
                pub unsafe fn target() -> Target {
                    Target {
                        glyphs: crate::glyph::GlyphTarget {
                            height: 528,
                            orientation: orientation(),
                        },
                    }
                }
                pub unsafe fn panel(_: &crate::glyph::GlyphTarget) -> bool {
                    true
                }
                pub unsafe fn replay_over(
                    plan: &Plan,
                    _: &crate::glyph::GlyphTarget,
                    strip: *mut u8,
                    _: i32,
                    _: i32,
                ) -> bool {
                    // The overlay covers the first byte of each strip.
                    strip.write(plan.0);
                    true
                }
            }
            #[derive(Clone, Copy, Debug)]
            pub enum Prepare {
                List,
                ListRows,
                ListDone,
                ListDrop,
                Defer,
            }
            pub struct List {
                pub frame: Raw,
                pub source: *const recipe::Source,
            }
            pub const UPDATE: usize = 280;
            unsafe fn xp_native_recorded_source() -> *const recipe::Source {
                world(|w| w.recorded.get().cast())
            }
            unsafe fn publish_source(source: *const recipe::Source) {
                note(if source.is_null() {
                    "forget"
                } else {
                    "publish"
                });
                world(|w| w.recorded.set(source.cast()));
            }
            /// The native list keeps its own source pointer in the storage that the update lends.
            #[repr(C)]
            struct NativeList(*const recipe::Source, bool);
            #[repr(C)]
            struct Rows(*mut NativeList, *mut u8, i32, i32);
            #[repr(C)]
            struct Done(*mut NativeList, *const recipe::Source, u32);
            #[repr(C)]
            struct Defer(*mut NativeList, *mut Baseline);
            unsafe fn xp_native_toolbar_prepare(operation: Prepare, request: Raw) -> bool {
                match operation {
                    Prepare::List => {
                        let r = &*request.cast::<List>();
                        note("list+");
                        r.frame
                            .cast::<NativeList>()
                            .write(NativeList(r.source, true));
                        !world(|w| w.refuse_list.get())
                    }
                    Prepare::ListRows => {
                        let r = &*request.cast::<Rows>();
                        r.1.write_bytes(0x4c, (r.3 * 99) as usize);
                        !(*r.0).0.is_null()
                    }
                    Prepare::ListDone => {
                        let r = &mut *request.cast::<Done>();
                        r.1 = (*r.0).0;
                        r.2 = world(|w| w.list_bands.get());
                        publish_source(r.1);
                        true
                    }
                    Prepare::ListDrop => {
                        note("list-");
                        if (*request.cast::<NativeList>()).1 {
                            note("source-");
                        }
                        true
                    }
                    Prepare::Defer => {
                        let r = &*request.cast::<Defer>();
                        if world(|w| w.refuse_defer.get()) {
                            note("defer?");
                            return false;
                        }
                        note("defer");
                        if let Some(list) = r.0.as_mut() {
                            list.1 = false;
                        }
                        world(|w| w.baseline.set(r.1));
                        true
                    }
                }
            }
            unsafe fn prepare<T>(operation: Prepare, request: &mut T) -> bool {
                xp_native_toolbar_prepare(operation, ptr::from_mut(request).cast())
            }
            pub mod pending {
                include!(env!("PENDING"));
            }

            /// One toolbar from its layers to the end of its upload.
            pub(crate) unsafe fn show(
                page: &FrozenPage,
                source: *const recipe::Source,
                direct: bool,
                bands: u32,
                previous: *const recipe::Source,
            ) -> Option<bool> {
                let mut frame = pending::Frame::new(true)?;
                let raw = ptr::from_ref(page).cast_mut();
                let ready = if direct {
                    let overlay = Some(Box::new(direct::Plan(0x0f)));
                    let layers = Box::new(direct::Layers { page: raw, overlay });
                    let mut history = crate::app::column_damage::History;
                    frame.direct(layers, source, &mut history)
                } else {
                    let frame_raw = ptr::null_mut();
                    frame.list(&mut List {
                        frame: frame_raw,
                        source,
                    })
                };
                if !ready {
                    return None;
                }
                page.0.set(page.0.get() + 1);
                frame.ready(
                    &EpubSession,
                    NonNull::from(page),
                    ptr::from_mut(&mut 0u8).cast(),
                );
                if direct {
                    crate::upload(page, bands);
                } else {
                    world(|w| w.list_bands.set(bands));
                }
                Some(frame.release(previous))
            }
        }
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
        pub unsafe extern "C" fn xp_app_column_damage(
            history: Option<&mut History>,
            screen: u8,
            plan: Option<&super::epub::toolbar_bands::direct::Plan>,
            seed: u32,
            out: &mut Window,
        ) {
            assert!(history.is_some() && screen == 6 && plan.is_some());
            let inverted = crate::world(|w| w.inverted.get());
            assert_eq!(seed, 2_166_136_261 ^ u32::from(inverted));
            if crate::world(|w| w.no_window.get()) {
                return;
            }
            *out = Window {
                previous: 3,
                current: 4,
                first: 5,
                end: 6,
            };
        }
    }
    pub mod scene {
        pub mod list {
            use std::ffi::c_void;
            pub type Use = Option<unsafe extern "C" fn(*mut c_void, *mut Rows)>;
            #[repr(C)]
            pub struct Rows {
                pub owner: *mut c_void,
                pub paint: unsafe extern "C" fn(*mut c_void, *mut u8, i32, i32) -> bool,
                pub popup: Option<unsafe extern "C" fn(*mut c_void, *const c_void) -> bool>,
                pub scratch: *mut u8,
            }
        }
    }
    pub mod stable_owner {
        pub unsafe fn allocate<T>(write: impl FnOnce(*mut T)) -> Option<Box<T>> {
            let mut slot = Box::<T>::new_uninit();
            write(slot.as_mut_ptr());
            Some(slot.assume_init())
        }
    }
    pub struct Resources {
        pub font_owner: Cell<Raw>,
    }
    pub struct App {
        pub epub: &'static epub::abi::XpEpubLeaves,
        pub resources: Resources,
    }
    pub fn app() -> Option<&'static App> {
        Some(Box::leak(Box::new(App {
            epub: &epub::abi::XpEpubLeaves,
            resources: Resources {
                font_owner: Cell::new(ptr::from_ref(fonts()).cast_mut().cast()),
            },
        })))
    }
}
struct Fonts(font_registry::Owner);
unsafe impl Sync for Fonts {}
static FONTS: Fonts = Fonts(font_registry::Owner {
    registry: font_registry::Registry {
        generation: &GENERATION,
    },
});
fn fonts() -> &'static font_registry::Owner {
    &FONTS.0
}
#[no_mangle]
unsafe extern "C" fn freeink_x3_abandon_band() {
    note("abandon");
}

use app::epub::{
    render_resources::renderer::FrozenPage,
    toolbar_bands::{list, pending, recipe, show},
    EpubSession,
};

unsafe fn panel_source(source: *mut display_source::DisplaySource) -> bool {
    if source.is_null() {
        note("source-");
        world(|w| w.installed.set(ptr::null_mut()));
        return true;
    }
    if world(|w| w.refuse_install.get()) {
        note("source?");
        return false;
    }
    note("source+");
    let s = &*source;
    assert!(s.struct_size as usize == size_of::<display_source::DisplaySource>());
    assert!(s.capacity == 80 * 99 && s.rows == 80 && s.width == 792);
    world(|w| w.installed.set(source));
    if world(|w| w.move_fonts.get()) {
        GENERATION.fetch_add(1, Ordering::Relaxed);
    }
    true
}

/// The refresh reads bands from the last row to the first one.
unsafe fn upload(page: &FrozenPage, bands: u32) {
    let source = &*world(|w| w.installed.get());
    let window = !world(|w| w.no_window.get());
    let portrait = world(|w| w.orientation.get()) == 0;
    let size = if window && portrait {
        let home = &*ptr::from_ref(source).cast::<display_source::DisplayHomeSource>();
        assert_eq!(
            (home.previous, home.current, home.first, home.end),
            (3, 4, 5, 6)
        );
        size_of::<display_source::DisplayHomeSource>()
    } else {
        size_of::<display_source::DisplaySource>()
    };
    assert_eq!(source.struct_size as usize, size);
    let paint = source.paint.unwrap();
    let flip = if world(|w| w.inverted.get()) { 0xff } else { 0 };
    for band in 0..bands {
        let first = 480 - band as usize * 80;
        let count = (528 - first).min(80);
        assert_eq!(
            paint(source.ctx, source.scratch, first as u16, count as u16),
            0
        );
        assert_eq!(*source.scratch, 0x0f ^ flip);
        let last = first + count - 1;
        assert_eq!(
            *source.scratch.add((count - 1) * 99 + 98),
            page.1 ^ last as u8 ^ flip
        );
    }
}
/// The next refresh writes the baseline and gives it back.
unsafe fn settle() {
    let baseline = world(|w| w.baseline.replace(ptr::null_mut()));
    ((*baseline).release)(baseline);
}

struct Case {
    page: FrozenPage,
    direct: recipe::Receipt,
    list: list::Receipt,
    previous: recipe::Source,
}
static READER: EpubSession = EpubSession;
fn source(owner: Raw) -> recipe::Source {
    recipe::Source {
        owner: recipe::Ptr(owner),
        replay: 1,
    }
}
impl Case {
    fn new() -> Box<Self> {
        let reader = ptr::from_ref(&READER);
        let mut case = Box::new(Self {
            page: FrozenPage(Cell::new(1), 0x31),
            direct: recipe::Receipt {
                source: source(ptr::null_mut()),
                reader: reader.cast_mut().cast(),
            },
            list: list::Receipt {
                source: source(ptr::null_mut()),
                pad: [0; 9],
                reader,
            },
            previous: source(ptr::null_mut()),
        });
        case.direct.source.owner.0 = ptr::from_mut(&mut case.direct).cast();
        case.list.source.owner.0 = ptr::from_mut(&mut case.list).cast();
        case
    }
    fn receipt(&self, direct: bool) -> *const recipe::Source {
        if direct {
            &self.direct.source
        } else {
            &self.list.source
        }
    }
    unsafe fn show(&self, direct: bool, bands: u32) -> Option<bool> {
        show(
            &self.page,
            self.receipt(direct),
            direct,
            bands,
            &self.previous,
        )
    }
    fn held(&self) -> u32 {
        self.page.0.get() - 1
    }
}

unsafe extern "C" fn read(raw: Raw, rows: *mut app::scene::list::Rows) {
    let mut out = [0u8; 80 * 99];
    let rows = &*rows;
    assert!(rows.popup.is_none() && rows.scratch.is_null());
    assert!((rows.paint)(rows.owner, out.as_mut_ptr(), 80, 80));
    raw.cast::<u8>().write(out[0]);
    // The rows refuse everything outside the panel.
    if out[0] == 0x0f {
        assert!(!(rows.paint)(rows.owner, out.as_mut_ptr(), 480, 80));
        assert!(!(rows.paint)(rows.owner, ptr::null_mut(), 0, 80));
        assert!(!(rows.paint)(rows.owner, out.as_mut_ptr(), -1, 1));
    }
}
/// A screenshot settles the panel first, then reads its rows.
unsafe extern "C" fn settle_and_read(raw: Raw, rows: *mut app::scene::list::Rows) {
    settle();
    read(raw, rows);
}

unsafe fn borrow(case: &Case, direct: bool, visit: app::scene::list::Use) -> Option<u8> {
    let mut first = 0u8;
    let source = case.receipt(direct).cast();
    pending::borrow(source, visit, ptr::from_mut(&mut first).cast()).then_some(first)
}

unsafe fn idle(direct: bool) {
    let case = Case::new();
    assert_eq!(case.show(direct, 7), Some(true));
    let expected = if direct {
        "source+ geometry open publish \"Reader toolbar bands=7\" defer"
    } else {
        "list+ geometry open publish \"Reader toolbar bands=7\" defer"
    };
    assert_eq!(events(), expected);
    assert_eq!(case.held(), 1);
    // A close, a percent dialog or sleep can still find the page.
    let page = NonNull::from(&case.page);
    assert!(pending::page() == Some(page) && pending::matches(&READER, page, 0));
    assert!(!pending::matches(&READER, page, 1));
    let other = FrozenPage(Cell::new(1), 0);
    assert!(!pending::matches(&READER, NonNull::from(&other), 0));
    assert_eq!(
        borrow(&case, direct, Some(read)),
        Some(if direct { 0x0f } else { 0x4c })
    );
    assert!(borrow(&case, !direct, Some(read)).is_none() && borrow(&case, direct, None).is_none());
    assert_eq!((events().as_str(), case.held()), ("", 1));
    // Another screen covers the toolbar, but the panel still needs its rows.
    world(|w| w.recorded.set(&raw const case.previous as _));
    assert!(pending::page().is_none() && !pending::matches(&READER, page, 0));
    settle();
    let expected = if direct {
        "close page- plan- strip-"
    } else {
        "close page- list-"
    };
    assert_eq!((events().as_str(), case.held()), (expected, 0));
    assert!(pending::page().is_none() && borrow(&case, direct, Some(read)).is_none());
}

unsafe fn screenshot(direct: bool) {
    let case = Case::new();
    case.show(direct, 7);
    events();
    let ink = if direct { 0x0f } else { 0x4c };
    assert_eq!(borrow(&case, direct, Some(settle_and_read)), Some(ink));
    assert_eq!(case.held(), 0);
    let expected = if direct {
        "close page- plan- strip-"
    } else {
        "close page- list-"
    };
    assert_eq!(events(), expected);
}

unsafe fn interrupted() {
    let case = Case::new();
    assert_eq!(case.show(true, 6), Some(false));
    // The old picture stays the source. The panel can still keep the rows of the failed one.
    assert_eq!(world(|w| w.recorded.get()), &raw const case.previous as _);
    assert_eq!(
        events(),
        "source+ geometry open publish \"Reader toolbar bands=6\" defer"
    );
    assert!(pending::page().is_none() && borrow(&case, true, Some(read)).is_none());
    settle();
    assert_eq!(
        (events().as_str(), case.held()),
        ("close page- plan- strip-", 0)
    );
}

unsafe fn no_baseline(direct: bool) {
    let case = Case::new();
    world(|w| w.refuse_defer.set(true));
    assert_eq!(case.show(direct, 7), Some(true));
    let expected = if direct {
        "source+ geometry open publish \"Reader toolbar bands=7\" defer? close page- source- plan- strip-"
    } else {
        "list+ geometry open publish \"Reader toolbar bands=7\" defer? close page- list- source-"
    };
    assert_eq!((events().as_str(), case.held()), (expected, 0));
}

unsafe fn refused() {
    let set = |f: fn(&World) -> &Cell<bool>, direct: bool, expected: &str| {
        let case = Case::new();
        world(|w| f(w).set(true));
        assert_eq!(case.show(direct, 7), None);
        assert_eq!((events().as_str(), case.held()), (expected, 0));
        world(|w| f(w).set(false));
    };
    set(|w| &w.refuse_strip, true, "plan-");
    set(|w| &w.refuse_install, true, "source? plan- strip-");
    set(|w| &w.move_fonts, true, "source+ source- plan- strip-");
    set(|w| &w.refuse_list, false, "list+ list- source-");
}

unsafe fn feed() {
    let case = Case::new();
    let mut frame = pending::Frame::new(false).unwrap();
    let layers = Box::new(app::epub::toolbar_bands::direct::Layers {
        page: ptr::from_ref(&case.page).cast_mut(),
        overlay: Some(Box::new(app::epub::toolbar_bands::direct::Plan(1))),
    });
    assert!(frame.direct(layers, case.receipt(true), &mut app::column_damage::History));
    let source = &*world(|w| w.installed.get());
    let paint = source.paint.unwrap();
    let mut other = [0u8; 80 * 99];
    events();
    for (out, first, count) in [
        (other.as_mut_ptr(), 480, 48),
        (source.scratch, 400, 80),
        (source.scratch, 480, 47),
        (source.scratch, 480, 0),
        (source.scratch, 440, 81),
        (source.scratch, 480, 49),
    ] {
        assert_eq!(paint(source.ctx, out, first, count), 1);
        assert_eq!(events(), "abandon");
    }
    assert_eq!(paint(source.ctx, source.scratch, 480, 48), 0);
    // Only the first band is fixed.
    assert_eq!(paint(source.ctx, source.scratch, 0, 80), 0);
    drop(frame);
    // A frame that never got a page gives none back.
    assert_eq!(events(), "source- plan- strip-");
}

unsafe fn foreign() {
    unsafe extern "C" fn release(_: *mut Baseline) {}
    // The baseline belongs to an image or a sleep frame. Its owner has another layout.
    let mut block = [0usize; 64];
    let baseline = block.as_mut_ptr().add(40).cast::<Baseline>();
    baseline.write(Baseline {
        release,
        transfer: ptr::null_mut(),
    });
    world(|w| w.baseline.set(baseline));
    let mut first = 0u8;
    assert!(pending::page().is_none());
    let raw = ptr::from_mut(&mut first).cast();
    assert!(!pending::borrow(ptr::null(), Some(foreign_read), raw) && first == 0);
}
unsafe extern "C" fn foreign_read(raw: Raw, _: *mut app::scene::list::Rows) {
    raw.cast::<u8>().write(1);
}

unsafe fn case(run: impl FnOnce()) {
    events();
    world(|w| {
        w.installed.set(ptr::null_mut());
        w.baseline.set(ptr::null_mut());
        w.recorded.set(ptr::null());
        w.refuse_defer.set(false);
    });
    run();
}

fn main() {
    let mut cases = 0;
    unsafe {
        for (inverted, orientation, no_window) in [
            (false, 0, false),
            (true, 0, false),
            (false, 1, false),
            (true, 0, true),
        ] {
            world(|w| {
                w.inverted.set(inverted);
                w.orientation.set(orientation);
                w.no_window.set(no_window);
            });
            if orientation == 0 {
                for direct in [true, false] {
                    case(|| idle(direct));
                    cases += 1;
                }
            }
            for direct in [true, false] {
                case(|| screenshot(direct));
                case(|| no_baseline(direct));
                cases += 2;
            }
            case(|| interrupted());
            case(|| refused());
            case(|| feed());
            case(|| foreign());
            cases += 4;
        }
    }
    println!("{cases} toolbar updates from install to baseline");
}
