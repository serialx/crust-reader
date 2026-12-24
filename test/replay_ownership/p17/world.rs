//! The list kit, the renderer and the panel are doubles. The picker's replay file, its cuts and
//! the shared title cutter are the live ones.
#![allow(dead_code)]
use std::{
    alloc::{GlobalAlloc, Layout, System},
    cell::{Cell, RefCell},
    ffi::c_void,
    ptr,
    sync::atomic::{AtomicBool, AtomicIsize, Ordering},
};
use xp_ui::scene::{Command, Kind};

type Raw = *mut c_void;

/// Refuse one block after DENY is set, and count what stays allocated.
struct Heap;
static LIVE: AtomicIsize = AtomicIsize::new(0);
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
struct World {
    log: RefCell<Vec<String>>,
    /// The source that the renderer shows.
    current: Cell<*const c_void>,
    /// The source of another screen.
    foreign: Cell<*const c_void>,
    fonts: Cell<u32>,
    file_metrics: Cell<bool>,
    measured: Cell<u32>,
    fail: Cell<&'static str>,
    copy: Cell<*mut app::scene::list::sleep_copy::Stored>,
}
thread_local!(static WORLD: World = World::default());
fn world<T>(f: impl FnOnce(&World) -> T) -> T {
    WORLD.with(f)
}
fn note(event: impl Into<String>) {
    world(|w| w.log.borrow_mut().push(event.into()));
}
/// The old picture of the picker is forgotten before anything else happens.
fn forgotten() -> bool {
    world(|w| w.current.get().is_null() || w.current.get() == w.foreign.get())
}
fn events() -> Vec<String> {
    world(|w| w.log.take())
}
fn fails(name: &str) -> bool {
    world(|w| w.fail.get() == name)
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
}
mod app {
    use super::*;
    pub mod abi {
        #[derive(Clone, Copy)]
        pub struct Text(&'static [u8]);
        impl Text {
            pub fn from_bytes(text: &[u8]) -> Self {
                // The live record holds a pointer. Each double reads it at once.
                Self(unsafe { std::mem::transmute::<&[u8], &'static [u8]>(text) })
            }
            pub fn string(&self) -> String {
                String::from_utf8(self.0.to_vec()).unwrap()
            }
        }
    }
    pub struct Resources {
        pub refresh: extern "C" fn(u8),
    }
    impl Resources {
        /// Ten pixels for each character.
        pub unsafe fn text_width(&self, text: abi::Text, font: i32, style: u8) -> i32 {
            assert_eq!((font, style), (5, 1));
            world(|w| w.measured.set(w.measured.get() + 1));
            text.string().chars().count() as i32 * 10
        }
    }
    extern "C" fn refresh(kind: u8) {
        assert_eq!(kind, xp_ui::scene::Refresh::Fast as u8);
        assert!(forgotten());
        note("refresh");
    }
    pub struct App {
        pub resources: &'static Resources,
        pub epub: (),
    }
    pub fn app() -> Option<&'static App> {
        static APP: App = App {
            resources: &Resources { refresh },
            epub: (),
        };
        Some(&APP)
    }
    #[path = "chapter_cuts.rs"]
    pub mod chapter_cuts;
    pub mod row_presenter {
        pub use super::chapter_cuts;
    }
    pub mod startup {
        pub mod replay {
            pub unsafe fn xp_native_simple_current(slot: super::super::Raw) -> bool {
                crate::world(|w| w.current.get() == slot.cast_const())
            }
        }
    }
    pub mod scene {
        use super::*;
        pub mod shown_list {
            use super::*;
            macro_rules! starts_with_source {
                ($record:ty: $first:ident) => {
                    const _: () = assert!(std::mem::offset_of!($record, $first) == 0);
                };
            }
            pub(crate) use starts_with_source;
            /// Like xp_native_menu_forget: only a source inside the record is dropped.
            pub unsafe fn withdraw<T>(record: *const T) {
                world(|w| {
                    if (record..record.add(1)).contains(&w.current.get().cast()) {
                        w.current.set(ptr::null());
                    }
                });
            }
        }
        pub mod list {
            use super::*;
            pub type Use = Option<unsafe extern "C" fn(Raw, Raw)>;
            pub type Replay = unsafe extern "C" fn(Raw, Use, Raw, Raw, bool) -> bool;
            pub struct Target {
                pub fonts: *const font_registry::Owner,
            }
            pub unsafe fn target() -> Target {
                static FONTS: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
                let fonts = *FONTS.get_or_init(|| {
                    Box::into_raw(Box::new(font_registry::Owner {
                        cache: Box::new(font_registry::Metrics).into(),
                    })) as usize
                });
                Target {
                    fonts: fonts as *const _,
                }
            }
            pub unsafe fn xp_native_source_publish(source: *const c_void) {
                world(|w| w.current.set(source));
                note("show");
            }
            pub mod layers {
                #[derive(Clone, Copy)]
                pub struct Receipt {
                    pub commands: u16,
                    pub partial: bool,
                    pub picture: u32,
                }
                impl Receipt {
                    pub fn partial(&self) -> bool {
                        self.partial
                    }
                }
            }
            pub mod record {
                pub unsafe fn generation(fonts: *const crate::font_registry::Owner) -> u32 {
                    assert!(!fonts.is_null());
                    // The next block is the one for the cut title.
                    crate::DENY.store(crate::fails("title"), std::sync::atomic::Ordering::Relaxed);
                    crate::world(|w| w.fonts.get())
                }
            }
            pub mod leaves {
                use super::*;
                pub enum Leaf {
                    Text(abi::Text),
                }
                impl Leaf {
                    pub unsafe fn label(text: *const u8) -> Option<Self> {
                        (!text.is_null()).then(|| {
                            Self::Text(abi::Text::from_bytes(
                                std::ffi::CStr::from_ptr(text.cast()).to_bytes(),
                            ))
                        })
                    }
                    pub fn string(&self) -> String {
                        let Self::Text(text) = self;
                        text.string()
                    }
                }
                /// The painter cuts a title that nobody has cut before.
                pub fn painted(c: &Command, text: String) -> String {
                    let most = c.rect.w as usize / 10;
                    if c.kind != Kind::TextHandle as u8 || text.chars().count() <= most {
                        return text;
                    }
                    text.chars().take(most - 2).chain(['…']).collect()
                }
                pub unsafe fn draw(
                    plan: *mut ui_plan::Plan,
                    c: &Command,
                    clip: xp_ui::scene::Rect,
                    leaf: &Leaf,
                    sample: &mut Option<()>,
                ) -> bool {
                    assert!(sample.is_none() && clip == c.rect);
                    (*plan).0.push(painted(c, leaf.string()));
                    true
                }
            }
            pub mod layered {
                use super::{layers::Receipt, *};
                use ui_plan::{Plan, Recorder};
                use xp_ui::scene::Scene;
                #[derive(Debug)]
                pub struct Refusal;
                #[derive(PartialEq)]
                pub enum Window {
                    None,
                    List,
                }
                #[derive(Clone, Copy, PartialEq)]
                pub enum Underlay {
                    Standard,
                }
                pub struct Style;
                impl Style {
                    pub const PLAIN: Self = Self;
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
                    pub signature: u32,
                }

                pub fn handle(c: &Command) -> bool {
                    c.kind == Kind::TextHandle as u8 || c.kind == Kind::HintText as u8
                }
                pub fn digest(picture: &[String]) -> u32 {
                    picture
                        .iter()
                        .flat_map(|s| s.bytes().chain([0]))
                        .fold(7, |d, b| u32::from(b) ^ d.wrapping_mul(16777619))
                }
                /// All handles are checked before the first one is drawn.
                unsafe fn record(scene: &Scene<'_>, r: &Recorder) -> Result<Vec<String>, Refusal> {
                    let (valid, resource) = (r.valid.unwrap(), r.resource.unwrap());
                    let mut plan = Plan::default();
                    let handles = || scene.commands.iter().filter(|c| handle(c));
                    assert_eq!(scene.commands[0].kind, Kind::Clear as u8);
                    if handles().any(|c| !valid(r.context, c.resource, c.generation)) {
                        return Err(Refusal);
                    }
                    assert!(!valid(r.context, handles().next().unwrap().resource, 2));
                    for c in handles() {
                        if !resource(r.context, &mut plan, c, c.rect, ptr::null(), 0) {
                            return Err(Refusal);
                        }
                    }
                    Ok(plan.0)
                }
                pub unsafe fn prepare(
                    _: &'static App,
                    scene: &Scene<'_>,
                    recorder: &Recorder,
                    _: Style,
                    window: Window,
                    history: Raw,
                ) -> Result<Installed, Refusal> {
                    assert!(window == Window::None && history.is_null());
                    let picture = record(scene, recorder)?;
                    // The panel reads the glyphs in, which moves the font table.
                    world(|w| w.fonts.set(w.fonts.get() + 1));
                    if fails("install") {
                        return Err(Refusal);
                    }
                    note(picture.join("|"));
                    Ok(Installed(Receipt {
                        commands: scene.commands.len() as u16,
                        partial: fails("partial"),
                        picture: digest(&picture),
                    }))
                }
                impl Installed {
                    pub unsafe fn finish(self) -> Shown {
                        note("finish");
                        Shown {
                            receipt: self.0,
                            complete: !fails("panel"),
                            bands: 2,
                            signature: 9,
                        }
                    }
                }
                #[allow(clippy::too_many_arguments)]
                pub unsafe fn replay(
                    _: &'static App,
                    scene: &Scene<'_>,
                    recorder: &Recorder,
                    _: Style,
                    published: Published<'_>,
                    visit: Use,
                    context: Raw,
                    out: Raw,
                ) -> Result<Option<Refusal>, Refusal> {
                    assert!(published.popups && published.signature == 9);
                    assert_eq!(published.source, world(|w| w.current.get()));
                    if scene.commands.len() != usize::from(published.receipt.commands) {
                        return Err(Refusal);
                    }
                    let picture = record(scene, recorder)?;
                    if digest(&picture) != published.receipt.picture {
                        return Err(Refusal);
                    }
                    match visit {
                        Some(visit) => visit(context, ptr::null_mut()),
                        None => *out.cast::<&str>() = "frozen",
                    }
                    Ok(None)
                }
            }
            pub mod sleep_copy {
                use super::{layered::*, layers::Receipt, leaves::Leaf, *};
                #[derive(PartialEq)]
                pub enum First {
                    Now,
                }
                /// The labels are owned. The live copy has its own test in p33.
                pub struct Stored(Vec<Command>, Vec<String>, Receipt);
                #[allow(clippy::too_many_arguments)]
                pub unsafe fn described(
                    _: &'static App,
                    commands: &[Command],
                    receipt: &Receipt,
                    sample: Option<()>,
                    underlay: Underlay,
                    first: First,
                    out: Raw,
                    leaf: &mut dyn FnMut(&Command) -> Option<Leaf>,
                ) -> bool {
                    assert!(sample.is_none());
                    assert!(underlay == Underlay::Standard && first == First::Now);
                    if fails("slot") || fails("commands") {
                        return false;
                    }
                    let mut labels = Vec::new();
                    for c in commands.iter().filter(|c| handle(c)) {
                        let Some(leaf) = leaf(c) else { return false };
                        labels.push(leaf.string());
                        if fails("leaf") {
                            return false;
                        }
                    }
                    let copy = Stored(commands.to_vec(), labels, *receipt);
                    if picture(&copy).is_none() || fails("capture") {
                        return false;
                    }
                    *out.cast::<&str>() = "copy";
                    world(|w| {
                        assert!(w.copy.replace(Box::into_raw(Box::new(copy))).is_null());
                    });
                    true
                }
                pub unsafe fn picture(copy: &Stored) -> Option<Vec<String>> {
                    let Stored(commands, labels, receipt) = copy;
                    let rows = commands.iter().filter(|c| handle(c)).zip(labels);
                    let picture: Vec<_> =
                        rows.map(|(c, s)| leaves::painted(c, s.clone())).collect();
                    let same = commands.len() == usize::from(receipt.commands)
                        && digest(&picture) == receipt.picture;
                    same.then_some(picture)
                }
            }
        }
    }
    pub mod epub {
        pub mod book_owner {
            pub mod log {
                pub fn message(_: (), level: u8, tag: &[u8], text: std::fmt::Arguments<'_>) {
                    assert_eq!((level, tag), (2, &b"FBF"[..]));
                    crate::note(text.to_string());
                }
            }
        }
        #[path = "../../chapters.rs"]
        pub mod chapters;
    }
}
use app::{
    epub::chapters::{Chapters, Frame},
    scene::list::sleep_copy,
};

const LOG: &str = "XtcReaderChapterSelection bands=2";
/// What fits in 100 pixels. A cut title stays one pixel below that, as in truncatedText.
const FIRST: &str = "The firs…|Second|Unnamed …|Select a chapter|Back";
const LATER: &str = "Second|Unnamed …|Fourth c…|Select a chapter|Back";

fn rows(first: u32) -> Vec<Command> {
    let row = |resource, kind: Kind, w| Command {
        kind: kind as u8,
        resource,
        generation: 1,
        font: 5,
        style: 1,
        max_lines: 1,
        rect: xp_ui::scene::Rect {
            x: 0,
            y: 0,
            w,
            h: 20,
        },
        ..Command::default()
    };
    let mut list = vec![Command {
        kind: Kind::Clear as u8,
        ..Command::default()
    }];
    list.extend((first..first + 3).map(|id| row(id, Kind::TextHandle, 100)));
    list.push(row(xp_ui::xtc::TITLE, Kind::TextHandle, 200));
    list.push(row(xp_ui::xtc::FOOTER, Kind::HintText, 50));
    list
}

fn shown(frame: &Frame, bank: usize) -> bool {
    world(|w| w.current.get()) == frame.bank(bank).cast_const().cast()
}
fn measured() -> u32 {
    world(|w| w.measured.replace(0))
}
fn fail(name: &'static str) {
    world(|w| w.fail.set(name));
}
/// The events of a draw that must succeed.
unsafe fn draw(frame: &Frame, list: &[Command], bank: usize) -> Vec<String> {
    events();
    assert!(frame.draw(list, bank) && shown(frame, bank ^ 1));
    events()
}
fn order(picture: &str) -> Vec<String> {
    [picture, "publish", "refresh", "finish", "show", LOG]
        .map(String::from)
        .to_vec()
}

unsafe fn cuts(frame: &Frame) {
    assert_eq!(draw(frame, &rows(1), 0), order(FIRST));
    let full = measured();
    let saved = frame.saved();
    // The clear command keeps the generation after the glyphs were read in.
    let fonts = world(|w| w.fonts.get());
    assert_eq!(
        u32::from(saved[0].text_start) | u32::from(saved[0].text_len) << 16,
        fonts
    );
    // "Second" fits, and the third row shows a translated label.
    let lengths: Vec<_> = saved[1..].iter().map(|c| c.text_len).collect();
    assert_eq!(lengths, ["The firs".len() as u16, 0, 0, 0, 0]);

    // A selection move draws the same lines with fewer measurements.
    assert_eq!(draw(frame, &rows(1), 1), order(FIRST));
    let moved = measured();
    assert!(moved < full, "{moved} {full}");
    // Another first row, other fonts, or another shown source start again.
    assert_eq!(draw(frame, &rows(2), 0), order(LATER));
    let later = measured();
    // The saved list starts at its first cut title, so a short first title is measured again
    // with all others. This costs time only.
    assert_eq!(draw(frame, &rows(2), 1), order(LATER));
    assert_eq!(measured(), later);
    draw(frame, &rows(1), 0);
    assert_eq!(measured(), full);
    world(|w| w.fonts.set(w.fonts.get() + 0x1_0000));
    draw(frame, &rows(1), 1);
    assert_eq!(measured(), full);
    let foreign = 0u64;
    world(|w| {
        w.foreign.set(ptr::from_ref(&foreign).cast());
        w.current.set(w.foreign.get());
    });
    assert!(frame.draw(&rows(1), 0) && measured() == full);
    world(|w| w.foreign.set(ptr::null()));

    // Without file metrics the whole name goes to the painter and no length survives.
    world(|w| w.file_metrics.set(false));
    assert_eq!(draw(frame, &rows(1), 1), order(FIRST));
    let saved = frame.saved();
    assert_eq!(
        (measured(), saved[0].text_len, saved[1].text_len),
        (0, 0, 0)
    );
    world(|w| w.file_metrics.set(true));
    draw(frame, &rows(1), 0);
    assert_eq!(measured(), full);
    // A picture without all its glyphs is shown, but its lengths are not used again.
    fail("partial");
    assert_eq!(draw(frame, &rows(1), 1), order(FIRST));
    fail("");
    measured();
    draw(frame, &rows(1), 0);
    assert_eq!(measured(), full);
    // The list is published also if the panel did not take every row.
    fail("panel");
    assert_eq!(draw(frame, &rows(1), 1), order(FIRST));
    fail("");
}

/// A refused draw publishes no hits, refreshes nothing and forgets the old picture.
unsafe fn refusals(frame: &Frame) {
    let list = rows(1);
    for bank in [0, 1] {
        for reason in ["install", "label", "title"] {
            draw(frame, &list, bank ^ 1);
            events();
            fail(reason);
            assert!(!frame.draw(&list, bank), "{reason}");
            fail("");
            assert!(world(|w| w.current.get().is_null()));
            assert_eq!(events(), Vec::<String>::new(), "{reason}");
        }
        measured();
        draw(frame, &list, bank);
        let full = measured();
        draw(frame, &list, bank ^ 1);
        assert!(measured() < full);
    }
}

unsafe extern "C" fn visit(count: Raw, _: Raw) {
    *count.cast::<u32>() += 1;
}
unsafe fn replay(frame: &Frame) {
    draw(frame, &rows(1), 0);
    let slot = world(|w| w.current.get()).cast_mut();
    let (owner, replay) = *slot.cast::<(Raw, app::scene::list::Replay)>();
    assert_eq!(owner, slot);
    let mut visits = 0u32;
    let count = ptr::from_mut(&mut visits).cast();
    let mut out = "";
    let rows = ptr::from_mut(&mut out).cast();
    // Exactly one of the visitor and the rows, and only for the shown source.
    assert!(!replay(
        ptr::null_mut(),
        Some(visit),
        count,
        ptr::null_mut(),
        false
    ));
    assert!(!replay(slot, Some(visit), count, rows, true));
    assert!(!replay(slot, None, ptr::null_mut(), ptr::null_mut(), false));
    world(|w| w.current.set(ptr::null()));
    assert!(!replay(slot, Some(visit), count, ptr::null_mut(), false));
    assert!(!replay(slot, None, ptr::null_mut(), rows, true));
    world(|w| w.current.set(slot));
    measured();
    assert!(replay(slot, Some(visit), count, ptr::null_mut(), false));
    assert!(replay(slot, Some(visit), count, ptr::null_mut(), true));
    assert_eq!((*count.cast::<u32>(), measured()), (2, 0));
    let mut ask = |repeat| {
        rows.cast::<&str>().write("");
        let done = replay(slot, None, ptr::null_mut(), rows, repeat);
        (done, *rows.cast::<&str>())
    };
    assert_eq!(ask(false), (true, "frozen"));
    // No memory for the copy refuses the request.
    for (reason, answer) in [
        ("slot", (false, "")),
        ("commands", (false, "")),
        ("leaf", (true, "frozen")),
        ("capture", (true, "frozen")),
    ] {
        fail(reason);
        assert_eq!(ask(true), answer, "{reason}");
    }
    // A changed label is not the shown picture.
    fail("changed");
    assert_eq!((ask(false), ask(true)), ((false, ""), (false, "")));
    fail("");
    assert_eq!(ask(true), (true, "copy"));
}

fn main() {
    world(|w| {
        w.fonts.set(0x1_0007);
        w.file_metrics.set(true);
    });
    unsafe {
        app::scene::list::target();
        drop(events());
        for part in [cuts, refusals, replay] {
            let before = LIVE.load(Ordering::Relaxed);
            let frame = Frame::new(&Chapters);
            part(&frame);
            frame.leave();
            assert!(world(|w| w.current.get().is_null()));
            drop(frame);
            drop(events());
            // The copy outlives the picker and its names.
            let copy = world(|w| w.copy.replace(ptr::null_mut()));
            if !copy.is_null() {
                let copy = Box::from_raw(copy);
                assert_eq!(sleep_copy::picture(&copy).unwrap().join("|"), FIRST);
            }
            assert_eq!(LIVE.load(Ordering::Relaxed), before, "leaked blocks");
        }
    }
    println!("Passed: cuts, refused draws and replay of the XTC chapter list");
}
