//! The list kit, the renderer and the panel are doubles. The displayed record with its leaves
//! and replay, and both kinds of saved cuts, are the live ones.
#![allow(dead_code)]
extern crate self as xp_core;
use std::{
    alloc::{GlobalAlloc, Layout, System},
    cell::{Cell, RefCell},
    collections::HashMap,
    ffi::{c_void, CStr, CString},
    ptr,
    sync::atomic::{AtomicBool, AtomicIsize, Ordering},
};
use xp_ui::scene::{Command, Kind};
#[path = "cases.rs"]
mod cases;

pub type Raw = *mut c_void;

/// Refuse one block after DENY is set, and count what stays allocated.
struct Heap;
pub static LIVE: AtomicIsize = AtomicIsize::new(0);
static DENY: AtomicBool = AtomicBool::new(false);
unsafe impl GlobalAlloc for Heap {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        if DENY.swap(false, Ordering::Relaxed) {
            return ptr::null_mut();
        }
        LIVE.fetch_add(1, Ordering::Relaxed);
        System.alloc(layout)
    }
    unsafe fn dealloc(&self, at: *mut u8, layout: Layout) {
        LIVE.fetch_sub(1, Ordering::Relaxed);
        at.write_bytes(0xa5, layout.size());
        System.dealloc(at, layout);
    }
}
#[global_allocator]
static HEAP: Heap = Heap;

#[derive(Default)]
pub struct World {
    log: RefCell<Vec<String>>,
    /// The source that the renderer shows.
    pub current: Cell<*const c_void>,
    pub fonts: Cell<u32>,
    pub file_metrics: Cell<bool>,
    pub measured: Cell<u32>,
    pub fail: Cell<&'static str>,
    pub copy: Cell<*mut app::scene::list::sleep_copy::Stored>,
}
thread_local!(static WORLD: World = World::default());
pub fn world<T>(f: impl FnOnce(&World) -> T) -> T {
    WORLD.with(f)
}
pub fn note(event: impl Into<String>) {
    world(|w| w.log.borrow_mut().push(event.into()));
}
pub fn events() -> Vec<String> {
    world(|w| w.log.take())
}
pub fn fails(name: &str) -> bool {
    world(|w| w.fail.get() == name)
}

/// The labels of one screen by handle. A live screen can change them after the picture.
#[derive(Default)]
pub struct Table(pub HashMap<u32, CString>);
impl Table {
    pub fn at(&self, handle: u32) -> *const u8 {
        self.0
            .get(&handle)
            .map_or(ptr::null(), |t| t.as_ptr().cast())
    }
}

pub mod i18n {
    pub mod ids {
        pub const STR_BACK: u16 = 0;
        pub const STR_SELECT: u16 = 1;
        pub const STR_OPEN: u16 = 2;
        pub const STR_DIR_UP: u16 = 3;
        pub const STR_DIR_DOWN: u16 = 4;
    }
}
pub mod glyph {
    #[derive(Debug)]
    pub struct Clip {
        pub left: i32,
        pub top: i32,
        pub right: i32,
        pub bottom: i32,
    }
}
mod font_registry {
    use std::cell::UnsafeCell;
    pub struct Metrics;
    impl Metrics {
        pub fn file_metrics(&self) -> bool {
            crate::world(|w| w.file_metrics.get())
        }
    }
    pub struct Owner {
        pub cache: UnsafeCell<Box<Metrics>>,
    }
}
mod font_runtime {
    pub mod screen {
        pub unsafe fn xp_font_screen_page_pixels(
            _: *const crate::font_registry::Owner,
            _: i32,
            text: *const std::ffi::c_char,
            styles: u8,
        ) {
            assert_eq!(*text as u8, b' ');
            crate::note(format!("space {styles}"));
        }
    }
}
mod ui_plan {
    use super::Raw;
    use xp_ui::scene::{Command, Rect};
    #[derive(Default)]
    pub struct Plan(pub Vec<String>);
    pub struct Recorder {
        pub context: Raw,
        pub valid: Option<unsafe extern "C" fn(Raw, u32, u32) -> bool>,
        pub resource:
            Option<unsafe extern "C" fn(Raw, *mut Plan, &Command, Rect, *const u8, usize) -> bool>,
        pub preview: Raw,
    }
    pub struct Triangle {
        pub coordinates: [i16; 6],
    }
    pub fn xp_ui_plan_ready(_: &Plan) -> bool {
        !crate::fails("plan")
    }
    pub fn xp_ui_plan_triangle(
        plan: &mut Plan,
        t: Triangle,
        clip: crate::glyph::Clip,
        _: u8,
        white: u8,
    ) {
        let box_ = [clip.left, clip.top, clip.right, clip.bottom];
        plan.0
            .push(format!("mark{:?}{box_:?}{white}", t.coordinates));
    }
}

/// Files and the status of the native Library header.
#[no_mangle]
unsafe extern "C" fn xp_native_library_header(
    c: &Command,
    clip: &xp_ui::scene::Rect,
    title: *const u8,
    sample: &app::epub::children::list::HeaderSample,
    hits: *mut app::library_list::session::HeaderHits,
    publish: bool,
) -> bool {
    assert!(c.resource == xp_ui::home::library_view::HEADER && *clip == c.rect);
    let title = CStr::from_ptr(title.cast()).to_str().unwrap();
    app::scene::list::leaves::scope(format!("library {title} {}", sample.percentage));
    match hits.as_mut() {
        Some(hits) if publish => {
            hits.published += 1;
            hits.scratch.fill(0x77);
        }
        Some(hits) => hits.scratch.fill(0x66),
        None => assert!(!publish),
    }
    note(format!("header {}", if hits.is_null() { "own" } else { "lent" }));
    !fails("header")
}

mod app {
    use super::*;
    pub mod text_paint {
        use super::{abi, scene::list::leaves, Command};
        /// The ordinary text painter reaches the open plan, like every native painter.
        pub unsafe fn paint(c: &Command, _: xp_ui::scene::Rect, text: abi::Text) {
            leaves::scope(leaves::line(c, text));
        }
    }
    pub mod abi {
        #[derive(Clone, Copy)]
        pub struct Text {
            pub data: *const u8,
            pub len: usize,
        }
        impl Text {
            pub fn from_bytes(text: &[u8]) -> Self {
                Self {
                    data: text.as_ptr(),
                    len: text.len(),
                }
            }
            pub fn from_terminated(text: &'static [u8]) -> Self {
                assert_eq!(text.last(), Some(&0));
                Self::from_bytes(&text[..text.len() - 1])
            }
            pub unsafe fn bytes(&self) -> Option<&[u8]> {
                Some(std::slice::from_raw_parts(self.data, self.len))
            }
            pub fn string(&self) -> String {
                String::from_utf8(unsafe { self.bytes() }.unwrap().to_vec()).unwrap()
            }
        }
    }
    pub struct Resources;
    impl Resources {
        /// Ten pixels for each character.
        pub unsafe fn text_width(&self, text: abi::Text, _: i32, _: u8) -> i32 {
            world(|w| w.measured.set(w.measured.get() + 1));
            text.string().chars().count() as i32 * 10
        }
        pub fn line_height(&self, _: i32) -> i32 {
            12
        }
        pub fn translate(&self, id: u16) -> abi::Text {
            abi::Text::from_bytes([&b"Back"[..], b"Select", b"Open", b"Up", b"Down"][id as usize])
        }
    }
    pub struct App {
        pub resources: &'static Resources,
        pub epub: (),
    }
    pub fn app() -> Option<&'static App> {
        static APP: App = App {
            resources: &Resources,
            epub: (),
        };
        Some(&APP)
    }
    pub mod hints {
        pub unsafe fn paint(_: &super::Resources, labels: &[super::abi::Text; 6], _: Option<()>) {
            let labels = labels.map(|t| t.string()).join(",");
            super::scene::list::leaves::scope(format!("keypad {labels}"));
        }
    }
    pub mod icons {
        pub const TRASH: u32 = 1;
        pub const BOOKMARK: u32 = 2;
        pub const KEY_DELETE: u32 = 3;
        pub fn list(id: u32) -> (*const u8, u16) {
            match id {
                TRASH => (b"trash".as_ptr(), 24),
                BOOKMARK => (b"bookmark".as_ptr(), 32),
                _ => (b"delete".as_ptr(), 28),
            }
        }
    }
    pub mod files {
        pub mod device {
            use crate::Table;
            pub struct Display(pub Table);
            pub unsafe fn replay_label(d: &Display, handle: u32) -> *const u8 {
                d.0.at(handle)
            }
        }
    }
    pub fn file_icon(name: &[u8]) -> u8 {
        assert_eq!(name, b"x.epub");
        4
    }
    pub mod library_list {
        pub mod session {
            use crate::Table;
            pub mod browser_widget {
                pub fn numbered_icon(number: u8, size: u16) -> *const u8 {
                    match (number, size) {
                        (4, 24) => b"x.epub".as_ptr(),
                        (b'7', 32) => b"seven".as_ptr(),
                        _ => panic!("unexpected icon {number} at size {size}"),
                    }
                }
            }
            pub struct Window(pub Table);
            pub struct HeaderHits {
                pub published: u32,
                pub scratch: [u8; 16],
            }
            pub unsafe fn replay_label(w: &Window, handle: u32) -> *const u8 {
                w.0.at(handle)
            }
        }
    }
    pub mod presentation_source {
        #[repr(C)]
        pub struct Source {
            pub owner: crate::Raw,
            pub replay: crate::app::scene::list::Replay,
        }
    }
    pub mod row_presenter {
        #[path = "chapter_cuts.rs"]
        pub mod chapter_cuts;
        #[path = "cuts.rs"]
        mod cuts;
        pub use cuts::Cuts;
        pub fn signature(_: &[xp_ui::scene::Command]) -> u64 {
            unreachable!()
        }
        pub fn extend(_: u64, _: &[u8]) -> u64 {
            unreachable!()
        }
    }
    pub mod epub {
        pub struct EpubSession;
        pub mod book_owner {
            pub mod log {
                pub fn with_tail(_: (), _: u8, tag: &[u8], text: std::fmt::Arguments<'_>, _: &[u8]) {
                    assert_eq!(tag, b"FBF");
                    crate::note(text.to_string());
                }
            }
        }
        pub mod option_popup {
            pub fn current_source() -> *const std::ffi::c_void {
                crate::world(|w| w.current.get())
            }
        }
        pub mod children {
            #[path = "displayed.rs"]
            pub mod displayed;
            pub mod list {
                #[repr(C)]
                #[derive(Clone, Copy, Default, Debug, PartialEq)]
                pub struct HeaderSample {
                    pub percentage: u16,
                    pub charging: u8,
                    pub clock: [u8; 10],
                }
            }
            pub mod owned {
                pub struct Percent(pub crate::cases::Overlay);
            }
            #[cfg(not(feature = "simple-band-compare"))]
            pub mod menu_underlay {
                use super::{displayed::Delivery, owned::Percent};
                pub type RowLabels = *const crate::Table;
                pub unsafe fn reader_label(labels: RowLabels, handle: u32) -> *const u8 {
                    (*labels).at(handle)
                }
                /// The live one builds the menu again. Its commands live only for this call.
                pub unsafe fn replay_percent(
                    owner: &Percent,
                    _: &super::super::EpubSession,
                    count: u16,
                    delivery: &mut Delivery,
                ) -> bool {
                    if count != 2 {
                        return false;
                    }
                    crate::note("menu again");
                    let commands = owner.0.commands();
                    delivery.deliver(&commands, &owner.0.labels())
                }
            }
        }
    }
    pub mod scene {
        use super::*;
        /// Every record starts with its source. p36 runs the shipping function.
        pub mod shown_list {
            macro_rules! starts_with_source {
                ($record:ty: $first:ident) => {
                    const _: () = assert!(std::mem::offset_of!($record, $first) == 0);
                };
            }
            pub(crate) use starts_with_source;
        }
        pub mod list {
            use super::*;
            pub type Use = Option<unsafe extern "C" fn(Raw, Raw)>;
            pub type Replay = unsafe extern "C" fn(Raw, Use, Raw, Raw, bool) -> bool;
            pub struct Glyphs {
                pub orientation: u8,
            }
            pub struct Target {
                pub fonts: *const font_registry::Owner,
                pub glyphs: Glyphs,
            }
            pub fn target() -> Target {
                static FONTS: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
                let fonts = *FONTS.get_or_init(|| {
                    Box::into_raw(Box::new(font_registry::Owner {
                        cache: Box::new(font_registry::Metrics).into(),
                    })) as usize
                });
                Target {
                    fonts: fonts as *const _,
                    glyphs: Glyphs { orientation: 0 },
                }
            }
            pub unsafe fn xp_native_source_publish(source: *const c_void) {
                world(|w| w.current.set(source));
                note("show");
            }
            pub mod layers {
                #[derive(Clone, Copy, Default)]
                pub struct Receipt {
                    pub commands: u16,
                    pub picture: u64,
                }
                #[derive(Debug)]
                pub struct Refusal;
            }
            pub mod record {
                pub struct Files;
                pub fn space(font: i32) -> Files {
                    assert_ne!(font, 0);
                    crate::note("space 1");
                    Files
                }
                pub fn generation(fonts: *const crate::font_registry::Owner) -> u32 {
                    assert!(!fonts.is_null());
                    // The next block is the one for the cut title.
                    crate::DENY.store(crate::fails("title"), std::sync::atomic::Ordering::Relaxed);
                    crate::world(|w| w.fonts.get())
                }
            }
            pub mod leaves {
                use super::{super::super::epub::children::list::HeaderSample, *};
                use ui_plan::Plan;
                #[derive(Clone, Copy)]
                pub struct Header {
                    pub title: *const u8,
                    pub theme_rect: bool,
                }
                impl Header {
                    pub fn titled(title: *const u8) -> Self {
                        Self {
                            title,
                            theme_rect: false,
                        }
                    }
                }
                #[derive(Clone, Copy)]
                pub struct Custom {
                    pub draw: unsafe extern "C" fn(
                        *const c_void,
                        *mut c_void,
                        &Command,
                        xp_ui::scene::Rect,
                    ) -> bool,
                    pub text: abi::Text,
                    pub words: [u32; 2],
                }
                #[derive(Clone, Copy)]
                pub enum Leaf {
                    Nothing,
                    Text(abi::Text),
                    Header(Header),
                    Footer {
                        labels: [abi::Text; 4],
                        mapped: bool,
                    },
                    Icon {
                        bits: *const u8,
                        size: u16,
                        scene_clip: bool,
                    },
                    Caption {
                        label: *const u8,
                        trailing: *const u8,
                        help: bool,
                    },
                    Custom(Custom),
                }
                impl Leaf {
                    pub unsafe fn label(text: *const u8) -> Option<Self> {
                        (!text.is_null()).then(|| {
                            Self::Text(abi::Text::from_bytes(
                                CStr::from_ptr(text.cast()).to_bytes(),
                            ))
                        })
                    }
                }
                thread_local!(static OPEN: Cell<*mut Plan> = Cell::new(ptr::null_mut()));
                /// Native paint reaches the plan of the open scope only.
                pub unsafe fn scope(text: String) {
                    let plan = OPEN.get();
                    assert!(!plan.is_null());
                    (*plan).0.push(text);
                }
                pub unsafe fn scoped<R>(
                    plan: *mut Plan,
                    _: Option<&xp_ui::scene::Rect>,
                    draw: impl FnOnce() -> R,
                ) -> R {
                    assert!(OPEN.replace(plan).is_null());
                    let result = draw();
                    OPEN.set(ptr::null_mut());
                    result
                }

                pub(in crate::app) enum Source<'a> {
                    List,
                    LibrarySleep,
                    Library(&'a mut crate::app::library_list::session::HeaderHits, bool),
                }

                #[inline(never)]
                pub(in crate::app) unsafe fn header(
                    plan: *mut Plan,
                    command: &Command,
                    clip: xp_ui::scene::Rect,
                    h: &Header,
                    sample: &mut Option<HeaderSample>,
                    source: Source,
                ) -> bool {
                    let (hits, publish) = match source {
                        Source::Library(hits, first) => (hits as *mut _, first),
                        Source::LibrarySleep => (ptr::null_mut(), false),
                        Source::List => unreachable!(),
                    };
                    let sample = status(sample);
                    scoped(plan, None, || {
                        crate::xp_native_library_header(command, &clip, h.title, &sample, hits, publish)
                    })
                }

                pub fn status(sample: &mut Option<HeaderSample>) -> HeaderSample {
                    *sample.get_or_insert_with(|| {
                        note("status");
                        HeaderSample {
                            percentage: 81,
                            ..Default::default()
                        }
                    })
                }
                unsafe fn z(text: *const u8) -> String {
                    CStr::from_ptr(text.cast()).to_str().unwrap().into()
                }
                pub unsafe fn line(c: &Command, text: abi::Text) -> String {
                    let text = text.string();
                    let most = c.rect.w as usize / 10;
                    if text.chars().count() <= most || c.max_lines == 0 {
                        format!("{text}@{}", c.rect.y)
                    } else {
                        // The painter cuts a title that nobody has cut before.
                        let cut: String = text.chars().take(most - 2).collect();
                        format!("{cut}…@{}", c.rect.y)
                    }
                }
                pub unsafe fn draw(
                    plan: *mut Plan,
                    c: &Command,
                    clip: xp_ui::scene::Rect,
                    leaf: &Leaf,
                    sample: &mut Option<HeaderSample>,
                ) -> bool {
                    let text = match *leaf {
                        Leaf::Nothing => return true,
                        Leaf::Text(text) => line(c, text),
                        Leaf::Header(h) => {
                            let percentage = status(sample).percentage;
                            format!("[{} {percentage} {}]", z(h.title), h.theme_rect)
                        }
                        Leaf::Footer { labels, mapped } => {
                            let labels = labels.map(|t| t.string()).join(",");
                            format!("({labels} {mapped})")
                        }
                        Leaf::Icon {
                            bits,
                            size,
                            scene_clip,
                        } => {
                            assert!(!scene_clip && !bits.is_null());
                            format!("icon{size}{}", *bits as char)
                        }
                        Leaf::Caption {
                            label,
                            trailing,
                            help,
                        } => {
                            assert!(help && trailing.is_null());
                            format!("help {}", z(label))
                        }
                        Leaf::Custom(ref own) => {
                            return (own.draw)(ptr::from_ref(own).cast(), plan.cast(), c, clip)
                                && ui_plan::xp_ui_plan_ready(&*plan);
                        }
                    };
                    (*plan).0.push(text);
                    ui_plan::xp_ui_plan_ready(&*plan)
                }
            }
            pub mod layered {
                use super::{
                    layers::{Receipt, Refusal},
                    *,
                };
                use ui_plan::{Plan, Recorder};
                use xp_ui::scene::Scene;
                #[derive(PartialEq, Debug)]
                pub enum Window {
                    None,
                    List,
                    ReaderMenu,
                }
                #[derive(Clone, Copy, PartialEq, Debug)]
                pub enum Underlay {
                    Standard,
                    Bookmarks,
                }
                pub struct Style {
                    pub underlay: Underlay,
                    pub invert: bool,
                }
                impl Style {
                    pub const PLAIN: Self = Self {
                        underlay: Underlay::Standard,
                        invert: false,
                    };
                }
                pub struct Published<'a> {
                    pub receipt: &'a mut Receipt,
                    pub source: *const c_void,
                    pub signature: u32,
                    pub popups: bool,
                }
                pub struct Installed(Receipt);
                pub struct Shown {
                    pub receipt: Receipt,
                    pub complete: bool,
                    pub bands: u16,
                }

                /// The number of commands and the picture tell two lists apart.
                pub fn receipt(commands: &[Command], picture: &[String]) -> Receipt {
                    let bytes = picture.iter().flat_map(|s| s.bytes().chain([0]));
                    Receipt {
                        commands: commands.len() as u16,
                        picture: bytes.fold(7, |d, b| u64::from(b) ^ d.wrapping_mul(1099511628211)),
                    }
                }
                pub fn same(a: &Receipt, b: &Receipt) -> bool {
                    (a.commands, a.picture) == (b.commands, b.picture)
                }
                /// All handles are checked before the first one is drawn.
                unsafe fn record(
                    scene: &Scene<'_>,
                    r: &Recorder,
                    style: &Style,
                ) -> Result<Vec<String>, Refusal> {
                    let (valid, resource) = (r.valid.unwrap(), r.resource.unwrap());
                    assert!(!style.invert && scene.generation == 1);
                    let mut plan = Plan::default();
                    let handles = || scene.commands.iter().filter(|c| c.resource != 0);
                    assert!(!valid(r.context, 1, 2));
                    if handles().any(|c| !valid(r.context, c.resource, c.generation)) {
                        return Err(Refusal);
                    }
                    for c in handles() {
                        if !resource(r.context, &mut plan, c, c.rect, ptr::null(), 0) {
                            return Err(Refusal);
                        }
                    }
                    if style.underlay != Underlay::Standard {
                        note(format!("{:?}", style.underlay));
                    }
                    Ok(plan.0)
                }
                pub unsafe fn prepare(
                    _: &'static App,
                    scene: &Scene<'_>,
                    recorder: &Recorder,
                    style: Style,
                    window: Window,
                    history: Raw,
                ) -> Result<Installed, Refusal> {
                    assert!(history.is_null());
                    let picture = record(scene, recorder, &style)?;
                    // The panel reads the glyphs in, which moves the font table.
                    world(|w| w.fonts.set(w.fonts.get() + 1));
                    if fails("install") {
                        return Err(Refusal);
                    }
                    note(format!("{window:?}"));
                    note(picture.join("|"));
                    Ok(Installed(receipt(scene.commands, &picture)))
                }
                impl Installed {
                    pub fn partial(&self) -> bool {
                        fails("partial")
                    }
                    pub unsafe fn finish(self) -> Shown {
                        note("finish");
                        Shown {
                            receipt: self.0,
                            complete: !fails("panel"),
                            bands: 2,
                        }
                    }
                }
                pub struct Again(pub String);
                pub unsafe fn reproduce(
                    _: &'static App,
                    scene: &Scene<'_>,
                    recorder: &Recorder,
                    style: Style,
                    shown: &Receipt,
                    signature: u32,
                ) -> Result<Again, Refusal> {
                    assert_eq!(signature, 0);
                    let picture = record(scene, recorder, &style)?;
                    if fails("frame") || !same(&receipt(scene.commands, &picture), shown) {
                        return Err(Refusal);
                    }
                    Ok(Again(picture.join("|")))
                }
                #[allow(clippy::too_many_arguments)]
                pub unsafe fn replay(
                    app: &'static App,
                    scene: &Scene<'_>,
                    recorder: &Recorder,
                    style: Style,
                    published: Published<'_>,
                    visit: Use,
                    context: Raw,
                    out: Raw,
                ) -> Result<Option<Refusal>, Refusal> {
                    // The panel popups of this source move to the frame.
                    assert!(published.popups);
                    // The source is the first member of the record, and owns itself.
                    assert_eq!(*published.source.cast::<*const c_void>(), published.source);
                    let shown = &*published.receipt;
                    let again =
                        reproduce(app, scene, recorder, style, shown, published.signature)?;
                    match visit {
                        Some(visit) => {
                            note(again.0);
                            visit(context, ptr::null_mut());
                        }
                        None => *out.cast::<String>() = again.0,
                    }
                    Ok(None)
                }
            }
            pub mod sleep_copy {
                use super::{
                    super::super::epub::children::list::HeaderSample,
                    layered::*,
                    layers::Receipt,
                    leaves::{Custom, Header, Leaf},
                    *,
                };
                #[derive(PartialEq)]
                pub enum First {
                    Now,
                    Reader,
                }
                /// The texts are owned, as in the live copy, which has its own test in p33.
                pub struct Stored {
                    commands: Vec<Command>,
                    leaves: Vec<(Leaf, Vec<CString>)>,
                    sample: Option<HeaderSample>,
                    receipt: Receipt,
                }
                unsafe fn own(leaf: Leaf) -> (Leaf, Vec<CString>) {
                    let z = |t: *const u8| CStr::from_ptr(t.cast()).to_owned();
                    let text = |t: &CString| abi::Text::from_bytes(t.to_bytes());
                    let owned = |t: abi::Text| CString::new(t.bytes().unwrap()).unwrap();
                    match leaf {
                        Leaf::Text(t) => {
                            let t = owned(t);
                            (Leaf::Text(text(&t)), vec![t])
                        }
                        Leaf::Header(h) => {
                            let title = z(h.title);
                            let copy = Header {
                                title: title.as_ptr().cast(),
                                ..h
                            };
                            (Leaf::Header(copy), vec![title])
                        }
                        Leaf::Footer { labels, mapped } => {
                            let texts = labels.map(owned);
                            let labels = std::array::from_fn(|i| text(&texts[i]));
                            (Leaf::Footer { labels, mapped }, texts.into())
                        }
                        Leaf::Caption {
                            label,
                            trailing,
                            help,
                        } => {
                            let label = z(label);
                            let copy = Leaf::Caption {
                                label: label.as_ptr().cast(),
                                trailing,
                                help,
                            };
                            (copy, vec![label])
                        }
                        // The status before the title holds zero bytes.
                        Leaf::Custom(c) if c.text.len != 0 => {
                            let mut bytes = c.text.bytes().unwrap().to_vec();
                            bytes.push(0);
                            let block = CString::from_vec_unchecked(bytes);
                            let kept = abi::Text {
                                data: block.as_ptr().cast(),
                                ..c.text
                            };
                            (Leaf::Custom(Custom { text: kept, ..c }), vec![block])
                        }
                        leaf => (leaf, Vec::new()),
                    }
                }
                #[allow(clippy::too_many_arguments)]
                pub unsafe fn described(
                    _: &'static App,
                    commands: &[Command],
                    receipt: &Receipt,
                    sample: Option<HeaderSample>,
                    underlay: Underlay,
                    first: First,
                    out: Raw,
                    leaf: &mut dyn FnMut(&Command) -> Option<Leaf>,
                ) -> bool {
                    use xp_ui::home::{file_view, library_view};
                    // covered() uses two Files rows without the regular footer.
                    let covered = matches!(commands, [_, a, b] if a.resource == 6 && b.resource == 6);
                    let shelf = covered || commands.iter().any(|c| {
                        matches!(c.resource, file_view::FOOTER | library_view::FOOTER)
                    });
                    assert!(underlay == Underlay::Standard);
                    assert!(first == if shelf { First::Now } else { First::Reader });
                    if fails("commands") {
                        return false;
                    }
                    let mut copy = Box::new(Stored {
                        commands: commands.to_vec(),
                        leaves: Vec::new(),
                        sample,
                        receipt: *receipt,
                    });
                    for c in commands.iter().filter(|c| c.resource != 0) {
                        let Some(leaf) = leaf(c) else { return false };
                        copy.leaves.push(own(leaf));
                        if fails("leaf") {
                            return false;
                        }
                    }
                    if picture(&copy).is_none() || fails("capture") {
                        return false;
                    }
                    *out.cast::<String>() = "copy".into();
                    world(|w| {
                        assert!(w.copy.replace(Box::into_raw(copy)).is_null());
                    });
                    true
                }
                pub unsafe fn picture(copy: &Stored) -> Option<String> {
                    let mut plan = ui_plan::Plan::default();
                    let mut sample = copy.sample;
                    let rows = copy.commands.iter().filter(|c| c.resource != 0);
                    for (c, (leaf, _)) in rows.zip(&copy.leaves) {
                        if !leaves::draw(&mut plan, c, c.rect, leaf, &mut sample) {
                            return None;
                        }
                    }
                    same(&layered::receipt(&copy.commands, &plan.0), &copy.receipt)
                        .then(|| plan.0.join("|"))
                }
            }
        }
    }
}

fn main() {
    unsafe { cases::run() }
}
