// SAFETY(unsafe_code): This host probe lends live owner buffers only during replay and uses System for every successful allocation.
//! The shipping records of four screens with a double of the list frame. It asks the recorder
//! for each command, as the real frame does, and logs what it gets.
#![allow(dead_code)]
extern crate self as crust_platform;
pub mod display_storage;
use core::ffi::{c_char, c_void};
use std::cell::{Cell, RefCell};
use std::ptr;
use xp_ui::scene::{Command, Kind, Rect};

type Raw = *mut c_void;

// The two provisional vectors in the reader copy. The allocator fails a single
// matching request. p33 exercises every allocation in the list frame itself.
use std::alloc::{GlobalAlloc, Layout as Block, System};
struct Allocator;
#[global_allocator]
static ALLOCATOR: Allocator = Allocator;
thread_local! {
    static REFUSE: Cell<usize> = const { Cell::new(0) };
}
unsafe impl GlobalAlloc for Allocator {
    unsafe fn alloc(&self, block: Block) -> *mut u8 {
        if block.size() == REFUSE.get() {
            REFUSE.set(0);
            return ptr::null_mut();
        }
        System.alloc(block)
    }
    unsafe fn dealloc(&self, address: *mut u8, block: Block) {
        System.dealloc(address, block)
    }
}


#[derive(Clone, Copy)]
struct World {
    source: *const c_void,
    /// The frame refuses a recording, a replay finds another picture, a copy has no memory.
    refuse: bool,
    changed: bool,
    no_copy: bool,
    partial: bool,
    /// The panel read every band.
    complete: bool,
    sd_title: bool,
    renewed: bool,
    files: bool,
    battery: u16,
    title: &'static std::ffi::CStr,
}
thread_local! {
    static LOG: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
    static WORLD: Cell<World> = const { Cell::new(World {
        source: ptr::null(), refuse: false, changed: false, no_copy: false, partial: false, complete: true,
        sd_title: true, renewed: false, files: false, battery: 70, title: c"Settings",
    }) };
}
fn world<R>(f: impl FnOnce(&mut World) -> R) -> R {
    let mut w = WORLD.get();
    let out = f(&mut w);
    WORLD.set(w);
    out
}
fn note(text: impl std::fmt::Display) {
    LOG.with_borrow_mut(|l| l.push(text.to_string()));
}
/// The events since the last call.
fn log() -> String {
    LOG.take().join("|")
}
fn command(kind: Kind, resource: u32) -> Command {
    Command {
        kind: kind as u8,
        resource,
        generation: 1,
        ..Command::default()
    }
}
/// A clear and one text handle for each resource. A row icon is a bitmap.
fn commands<const N: usize>(resources: &[u32]) -> [Command; N] {
    let mut out = [Command::default(); N];
    out[0].kind = Kind::Clear as u8;
    for (to, &id) in out[1..].iter_mut().zip(resources) {
        let icon = id < 0x1000 && id % 4 == 0;
        *to = command(if icon { Kind::Bitmap } else { Kind::TextHandle }, id);
    }
    out
}

mod xp_core {
    pub mod i18n {
        pub mod ids {
            pub const STR_BACK: u16 = 1;
            pub const STR_DIR_DOWN: u16 = 2;
            pub const STR_DIR_UP: u16 = 3;
            pub const STR_FILE_TRANSFER: u16 = 4;
            pub const STR_SELECT: u16 = 5;
            pub const STR_SETTINGS_TITLE: u16 = 6;
            pub const STR_PREVIEW: u16 = 7;
            pub const STR_TEXT_SETTINGS: u16 = 8;
        }
    }
}
mod font_sd {
    pub struct Control;
    impl Control {
        pub fn face(&self, _: i32) -> Option<()> {
            crate::WORLD.get().sd_title.then_some(())
        }
    }
    pub fn control(_: *const ()) -> Control {
        Control
    }
}
mod ui_plan {
    pub struct Plan;
    pub struct Recorder {
        pub context: *mut std::ffi::c_void,
        pub valid: Option<unsafe extern "C" fn(*mut std::ffi::c_void, u32, u32) -> bool>,
        pub resource: Option<
            unsafe extern "C" fn(
                *mut std::ffi::c_void, *mut Plan, &xp_ui::scene::Command, xp_ui::scene::Rect, *const u8, usize,
            ) -> bool,
        >,
        pub preview: *mut std::ffi::c_void,
    }
}

mod app {
    pub mod buttons {
        pub fn map_labels(labels: &mut [*const u8; 4]) {
            labels.reverse();
        }
    }
    use super::*;
    pub mod abi {
        #[derive(Clone, Copy)]
        pub struct Text {
            pub data: *const u8,
            pub len: usize,
        }
        impl Text {
            pub fn from_bytes(bytes: &[u8]) -> Self {
                Self { data: bytes.as_ptr(), len: bytes.len() }
            }
            pub unsafe fn text(&self) -> String {
                String::from_utf8_lossy(std::slice::from_raw_parts(self.data, self.len)).into()
            }
        }
    }
    pub struct Resources;
    impl Resources {
        pub unsafe fn translate(&self, id: u16) -> abi::Text {
            use crate::xp_core::i18n::ids::*;
            let text: &[u8] = match id {
                STR_BACK => b"Back\0",
                STR_DIR_DOWN => b"Down\0",
                STR_DIR_UP => b"Up\0",
                STR_FILE_TRANSFER => b"Transfer\0",
                STR_SELECT => b"Select\0",
                STR_SETTINGS_TITLE => WORLD.get().title.to_bytes_with_nul(),
                STR_PREVIEW => b"Preview\0",
                STR_TEXT_SETTINGS => b"Text\0",
                _ => unreachable!(),
            };
            abi::Text::from_bytes(text.split_last().unwrap().1)
        }
    }
    pub struct Epub {
        pub log: unsafe fn(u8, abi::Text, abi::Text),
    }
    impl Epub {
        pub unsafe fn log_line(&self, severity: u8, origin: abi::Text, text: abi::Text) {
            // SAFETY: the installed probe reads both borrowed spans synchronously.
            unsafe { (self.log)(severity, origin, text) }
        }
    }
    pub struct App {
        pub resources: &'static Resources,
        pub epub: &'static Epub,
    }
    unsafe fn write(_: u8, tag: abi::Text, text: abi::Text) {
        note(format_args!("{}: {}", tag.text(), text.text()));
    }
    static APP: App = App { resources: &Resources, epub: &Epub { log: write } };
    pub fn app() -> Option<&'static App> {
        Some(&APP)
    }
    pub mod icons {
        pub unsafe fn settings_bits(row: usize) -> *const u8 {
            (0x100 + row) as *const u8
        }
    }
    pub mod presentation_source {
        use super::*;
        pub type Use = Option<unsafe extern "C" fn(Raw, Raw)>;
        pub type Replay = unsafe extern "C" fn(Raw, Use, Raw, Raw, bool) -> bool;
        #[repr(C)]
        #[derive(Clone, Copy)]
        pub struct Source {
            pub owner: Raw,
            pub replay: Replay,
        }
        extern "C" {
            pub fn xp_native_recorded_source() -> *const Source;
        }
    }
    pub mod network_modes {
        use super::*;
        #[derive(Clone, Copy)]
        pub struct ModeRows;
        pub struct Labels;
        impl ModeRows {
            pub fn labels(&self, _: &App) -> Labels {
                Labels
            }
        }
        impl Labels {
            pub fn icon(&self, handle: u32) -> Option<*const u8> {
                (handle == 4).then_some(0x200 as *const u8)
            }
            pub fn text(&self, handle: u32) -> Result<abi::Text, ()> {
                if handle == 1 { Ok(abi::Text::from_bytes(b"Join")) } else { Err(()) }
            }
        }
    }
    pub mod status_preview {
        use super::*;
        pub struct Preview {
            pub digits: bool,
        }
        impl Preview {
            pub const SAMPLE_BYTES: usize = 9;
            pub fn digits(&self) -> bool {
                self.digits
            }
            pub fn reset(&mut self) {
                note("preview reset");
            }
            pub fn place(&self) -> (i16, i16) {
                (5, 6)
            }
            pub unsafe fn record(&mut self, _: &mut crate::ui_plan::Plan) -> bool {
                note("preview live");
                true
            }
            pub unsafe fn sample(&mut self) -> bool {
                note("preview sample");
                true
            }
            pub unsafe fn caption(_: *const u8) -> (i16, i16) {
                (7, 8)
            }
            pub unsafe fn repeat(_: *const u8, _: &mut crate::ui_plan::Plan) -> bool {
                note("preview saved");
                true
            }
        }
    }

    pub mod scene {
        pub use super::super::app::startup::SimpleScreen;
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
        pub fn wire(_: &xp_ui::scene::Scene<'_>) {}
        pub unsafe fn simple_screen(_: &Resources, _: SimpleScreen, _: *const u8, _: &(), _: &xp_ui::ffi::Paint) -> u8 {
            note("buffered");
            1
        }
        pub mod list_host {
            #[path = "/bank.rs"]
            pub mod bank;
        }
        pub mod list {
            #[path = "/publication.rs"]
            pub mod publication;
            use super::*;
            pub use crate::app::presentation_source::{Replay, Use};
            pub struct Glyphs {
                pub fonts: *const (),
            }
            pub unsafe fn target() -> Glyphs {
                Glyphs { fonts: ptr::null() }
            }
            pub mod leaves {
                use super::*;
                use crate::ui_plan::Plan;
                use crate::app::epub::children::list::HeaderSample;
                include!("/leaves.rs");

                fn string(p: *const u8) -> String {
                    if p.is_null() {
                        return "-".into();
                    }
                    unsafe { String::from_utf8_lossy(terminated(p)).into() }
                }
                pub unsafe fn scoped<R>(_: *mut Plan, _: Option<&Rect>, draw: impl FnOnce() -> R) -> R {
                    draw()
                }
                pub unsafe fn line(_: *mut Plan, _: &Command, _: Rect, at: (i16, i16), text: abi::Text) -> bool {
                    note(format_args!("line {at:?} {}", text.text()));
                    true
                }
                pub unsafe fn draw(
                    plan: *mut Plan, command: &Command, clip: Rect, leaf: &Leaf, sample: &mut Option<HeaderSample>,
                ) -> bool {
                    let text = match *leaf {
                        Leaf::Nothing => "nothing".into(),
                        Leaf::Text(text) => text.text(),
                        Leaf::Header(h) => {
                            let now = HeaderSample { percentage: WORLD.get().battery };
                            let sample = sample.get_or_insert(now);
                            let cut = if h.cut.is_null() { "" } else { " cut" };
                            if let Some(cut) = h.cut.as_mut() {
                                if cut.text_len == 0 {
                                    cut.text_len = 3;
                                }
                            }
                            let theme = if h.theme_rect { " theme" } else { "" };
                            format!("[{} {} {}%{cut}{theme}]", string(h.title), string(h.trailing), sample.percentage)
                        }
                        Leaf::Footer { labels, mapped } => {
                            let labels: Vec<_> = labels.iter().map(|l| l.text()).collect();
                            format!("({}){}", labels.join(","), if mapped { "=" } else { "" })
                        }
                        Leaf::Icon { bits, scene_clip, .. } => {
                            format!("icon {:x}{}", bits as usize, if scene_clip { " scene" } else { "" })
                        }
                        Leaf::Caption { label, help, .. } => format!("caption {} {help}", string(label)),
                        Leaf::Custom(ref own) => {
                            return (own.draw)(ptr::from_ref(own).cast(), plan.cast(), command, clip)
                        }
                    };
                    note(text);
                    true
                }
            }
            pub mod layers {
                #[derive(Debug, PartialEq)]
                pub enum Refusal {
                    Memory,
                    Changed,
                    Display,
                }
                #[derive(Clone, Copy, Default)]
                pub struct Receipt {
                    pub commands: u16,
                    pub popups: u8,
                }
            }
            pub mod memo {
                use super::*;
                use crate::app::epub::children::list::HeaderSample;
                #[derive(Clone, Copy, Default)]
                pub struct Memo {
                    pub receipt: layers::Receipt,
                    pub signature: u32,
                    pub sample: Option<HeaderSample>,
                }
                impl Memo {
                    pub unsafe fn published(&mut self, source: Raw) -> layered::Published<'_> {
                        layered::Published {
                            receipt: &mut self.receipt,
                            source: source.cast_const(),
                            signature: self.signature,
                            popups: true,
                        }
                    }
                    pub unsafe fn finish(memo: *mut Self, shown: layered::Installed, source: *const c_void, name: &str) {
                        (*memo).receipt.commands = shown.commands;
                        (*memo).signature = 9;
                        if WORLD.get().complete && !source.is_null() {
                            world(|w| w.source = source);
                            note(format_args!("{name} published"));
                        } else {
                            note(format_args!("{name} shown"));
                        }
                    }
                }
            }
            pub mod record {
                pub struct Files;
                impl Drop for Files {
                    fn drop(&mut self) {
                        crate::world(|w| w.files = false);
                    }
                }
                pub unsafe fn space(font: i32) -> Files {
                    crate::note(format_args!("space {font}"));
                    Files
                }
                pub unsafe fn files() -> Files {
                    crate::world(|w| w.files = true);
                    Files
                }
                pub unsafe fn generation(_: *const ()) -> u32 {
                    7
                }
            }
            pub mod layered {
                use super::{layers::{Receipt, Refusal}, *};
                use crate::ui_plan::{Plan, Recorder};
                use xp_ui::scene::Scene;
                #[derive(Clone, Copy, Debug)]
                pub enum Window { None, Popups }
                #[derive(Clone, Copy, Debug)]
                pub enum Underlay { Standard, StatusDigits, Settings }
                #[derive(Clone, Copy)]
                pub struct Style {
                    pub underlay: Underlay,
                }
                impl Style {
                    pub const PLAIN: Self = Self { underlay: Underlay::Standard };
                }
                pub struct Installed {
                    pub commands: u16,
                }
                impl Installed {
                    pub fn partial(&self) -> bool {
                        WORLD.get().partial
                    }
                    pub fn renew(&mut self) -> bool {
                        note("renew");
                        true
                    }
                }
                pub struct Published<'a> {
                    pub receipt: &'a mut Receipt,
                    pub source: *const c_void,
                    pub signature: u32,
                    pub popups: bool,
                }
                pub struct Again;
                impl Again {
                    pub unsafe fn give(self, _: &Receipt, publish: bool, out: Raw) -> Result<(), Refusal> {
                        assert!(publish);
                        note(format_args!("give {}", out as usize));
                        Ok(())
                    }
                    pub unsafe fn lend(
                        self, published: Published<'_>, visit: Use, context: Raw, out: Raw,
                    ) -> Result<Option<Refusal>, Refusal> {
                        assert!(published.popups && !published.source.is_null() && published.signature == 9);
                        match visit {
                            Some(visit) => visit(context, ptr::null_mut()),
                            None => self.give(published.receipt, true, out)?,
                        }
                        Ok(None)
                    }
                }
                unsafe fn run(scene: &Scene<'_>, recorder: &Recorder) -> Result<(), Refusal> {
                    assert_eq!(scene.commands[0].kind, Kind::Clear as u8);
                    for c in &scene.commands[1..] {
                        if !recorder.valid.unwrap()(recorder.context, c.resource, c.generation)
                            || !recorder.resource.unwrap()(
                                recorder.context, &mut Plan, c, Rect::default(), ptr::null(), 0)
                        {
                            return Err(Refusal::Memory);
                        }
                    }
                    Ok(())
                }
                pub unsafe fn prepare(
                    _: &App, scene: &Scene<'_>, recorder: &Recorder, style: Style, window: Window, history: Raw,
                ) -> Result<Installed, Refusal> {
                    assert!(history.is_null());
                    note(format_args!("prepare {:?} {window:?}", style.underlay));
                    if WORLD.get().refuse {
                        return Err(Refusal::Memory);
                    }
                    run(scene, recorder)?;
                    Ok(Installed { commands: scene.commands.len() as u16 })
                }
                pub unsafe fn reproduce(
                    _: &App, scene: &Scene<'_>, recorder: &Recorder, style: Style, receipt: &Receipt, signature: u32,
                ) -> Result<Again, Refusal> {
                    if usize::from(receipt.commands) != scene.commands.len() || WORLD.get().changed {
                        return Err(Refusal::Changed);
                    }
                    note(format_args!("again {:?} {signature}", style.underlay));
                    run(scene, recorder)?;
                    Ok(Again)
                }
            }
            pub mod sleep_copy {
                use super::{layers::Receipt, leaves::Leaf, *};
                use crate::app::epub::children::list::HeaderSample;
                #[derive(Clone, Copy, Debug)]
                pub enum First { Now, Later, Reader, ReaderPreview }
                pub unsafe fn described(
                    _: &App, commands: &[Command], receipt: &Receipt, sample: Option<HeaderSample>,
                    underlay: layered::Underlay, first: First, out: Raw, leaf: &mut dyn FnMut(&Command) -> Option<Leaf>,
                ) -> bool {
                    assert_eq!(usize::from(receipt.commands), commands.len());
                    note(format_args!("copy {underlay:?} {first:?}"));
                    if WORLD.get().no_copy {
                        return false;
                    }
                    if matches!(first, First::Reader | First::ReaderPreview) {
                        assert!(commands[1..].iter().all(|c| c.generation == 1));
                        if WORLD.get().changed {
                            return false;
                        }
                    }
                    let mut sample = sample;
                    for c in &commands[1..] {
                        let Some(leaf) = leaf(c) else { return false };
                        assert!(!matches!(leaf, Leaf::Header(h) if !h.cut.is_null()), "A copy with the live cut");
                        leaves::draw(&mut crate::ui_plan::Plan, c, Rect::default(), &leaf, &mut sample);
                    }
                    true
                }
            }
        }
    }

    pub mod startup {
        use super::*;
        pub fn version() -> &'static std::ffi::CStr {
            c"1.0"
        }
        #[derive(Clone, Copy)]
        pub enum SimpleScreen { SettingsRoot, NetworkModes }
        pub mod replay {
            use super::*;
            use crate::app::{abi, scene::{self, list::Use}};
            use crate::xp_core::i18n::ids::STR_SETTINGS_TITLE;
            use xp_ui::{ffi::Paint, scene::{Refresh, Scene}};
            pub unsafe fn xp_native_simple_current(slot: Raw) -> bool {
                WORLD.get().source == slot.cast_const()
            }
            #[path = "/menu.rs"]
            pub mod menu;
        }
    }

    pub mod settings {
        use super::*;
        pub use xp_ui::ffi::SceneView;
        #[repr(C)]
        pub struct RemapCaptions {
            pub labels: [*const c_char; 4],
        }
        #[repr(C)]
        pub struct PaintedList {
            pub commands: *mut Command,
            pub rows: *const xp_ui::settings::settings_ffi::DataRow,
            pub title: *const c_char,
            pub trailing: *const c_char,
            pub footer: [*const c_char; 4],
            pub capacity: u16,
            pub count: u16,
            pub section: u8,
            pub remap_captions: *const RemapCaptions,
            pub preview: *mut status_preview::Preview,
        }
        pub mod painted {
            use super::*;
            pub struct Arena {
                pub start: *mut Command,
                pub capacity: u16,
                pub bytes: usize,
            }
            impl Arena {
                pub fn pointer(&self) -> *mut Command { self.start }
                pub fn capacity(&self) -> u16 { self.capacity }
                pub fn allocation(&self) -> std::alloc::Layout {
                    std::alloc::Layout::from_size_align(self.bytes, align_of::<Command>()).unwrap()
                }
            }
            #[path = "/painted.rs"]
            pub mod recorded;
        }
        pub use painted::recorded;
    }

    pub mod wifi {
        use super::*;
        pub use xp_ui::ffi::SceneView;
        pub mod wifi_owner {
            #[derive(Clone, Copy)]
            pub struct PresentedText(pub &'static str);
        }
        use wifi_owner::PresentedText;
        use xp_ui::network::wifi_physical::{DrawKind, PaintData};
        pub struct Wifi {
            pub hits: std::cell::UnsafeCell<[u64; 32]>,
            pub commands: Vec<Command>,
            /// What the radio has now, and what the frame kept.
            pub live: Cell<&'static str>,
            pub kept: Cell<Option<PresentedText>>,
            pub snapshot: bool,
        }
        impl Wifi {
            pub fn presentation_storage(&self) -> Raw {
                self.hits.get().cast()
            }
            pub fn presented_commands(&self, count: u16) -> Option<*const Command> {
                (usize::from(count) <= self.commands.len()).then_some(self.commands.as_ptr())
            }
            pub fn keep_text(&self) -> bool {
                note("keep text");
                if self.snapshot {
                    self.kept.set(Some(PresentedText(self.live.get())));
                }
                self.snapshot
            }
            pub unsafe fn kept_text(&self) -> PresentedText {
                self.kept.get().expect("No text was kept")
            }
            pub fn has_resource(&self, id: u32) -> bool {
                id != 0
            }
            pub fn labels(&self, c: &Command, saved: Option<&PresentedText>) -> Option<PaintData> {
                let text = saved.map_or(self.live.get(), |t| t.0);
                let empty = c"".as_ptr();
                let label = |t: &'static str| match t {
                    "old" => c"old".as_ptr(),
                    _ => c"new".as_ptr(),
                };
                let (kind, first, second) = match c.resource {
                    1 => (DrawKind::Header, c"Wi-Fi".as_ptr(), label(text)),
                    2 => (DrawKind::Subheader, c"MAC".as_ptr(), empty),
                    3 => (DrawKind::Help, c"Legend".as_ptr(), empty),
                    5 => (DrawKind::FlowText, label(text), empty),
                    6 => (DrawKind::Footer, c"Back".as_ptr(), c"Join".as_ptr()),
                    _ => return None,
                };
                Some(PaintData { labels: [first, second, empty, empty], kind })
            }
        }
        pub mod paint {
            use super::*;
            pub unsafe fn recorded(_: &Resources, _: &Command, _: Rect, label: *const c_char, kind: DrawKind) {
                note(format_args!("{} {}", std::ffi::CStr::from_ptr(label).to_str().unwrap(), kind as u32));
            }
        }
        #[path = "/wifi.rs"]
        pub mod replay;
    }

    pub mod epub {
        use super::*;
        pub mod display {
            pub enum Query { Inverted }
            pub trait Physical {
                fn query(&self, q: Query) -> u32;
            }
            impl Physical for super::Epub {
                fn query(&self, _: Query) -> u32 {
                    0
                }
            }
        }
        pub mod children {
            pub mod list {
                #[derive(Clone, Copy, Debug, Default)]
                pub struct HeaderSample {
                    pub percentage: u16,
                }
            }
            pub mod text {
                use crate::{app::abi, note, world, Raw, WORLD};
                use core::{cell::{Cell, UnsafeCell}, ffi::{c_void, CStr}, mem::MaybeUninit, ptr};
                use xp_ui::{ffi::SceneView, scene::{Command, Rect}};
                use crate::xp_core::i18n::ids;
                const HEADER: u32 = 0x8000_0001;
                const FOOTER: u32 = 0x8000_0002;
                const PREVIEW: u32 = 0x8000_0020;
                type Hits = [u64; 32];
                fn app() -> &'static crate::app::App {
                    crate::app::app().unwrap()
                }
                #[derive(Default)]
                pub struct Theme {
                    pub spacing: i16,
                }
                #[derive(Default)]
                pub struct Layout {
                    pub preview_padding: i16,
                    pub theme: Theme,
                }
                pub struct Frame {
                    pub commands: Vec<Command>,
                    pub layout: Layout,
                    pub caption: [u8; 8],
                }
                pub struct Owner {
                    pub frame: UnsafeCell<Frame>,
                    pub scratch: UnsafeCell<MaybeUninit<Hits>>,
                    pub native: UnsafeCell<[u32; 4]>,
                    pub hits: Cell<u64>,
                    pub generation: Cell<u32>,
                }
                impl Owner {
                    pub unsafe fn text(&self, h: u32) -> Option<abi::Text> {
                        match h {
                            FOOTER => Some(abi::Text::from_bytes(b"Select")),
                            1 => Some(abi::Text::from_bytes(b"Row")),
                            _ => None,
                        }
                    }
                }
                unsafe extern "C" fn valid(raw: Raw, h: u32, g: u32) -> u8 {
                    let owner = &*raw.cast::<Owner>();
                    u8::from(g == owner.generation.get() && (matches!(h, HEADER | FOOTER | PREVIEW) || owner.text(h).is_some()))
                }
                unsafe fn publish_hits(raw: Raw) {
                    let owner = &*raw.cast::<Owner>();
                    owner.hits.set((*owner.scratch.get()).assume_init_ref()[0]);
                    note("hits");
                }
                pub mod text_settings {
                    pub mod preview {
                        use super::super::*;
                        use std::slice;
                        // Preview records
                        pub struct Preview {
                            key: Key,
                            geometry: Geometry,
                            page: *const [u8],
                        }
                        impl Preview {
                            // Preview storage
                            pub unsafe fn layout(storage: Raw, font: i32, _: Rect, padding: i16, gap: i16) -> Option<Self> {
                                assert!(font != 0 && padding == 4 && gap == 2);
                                note(format_args!("page {font} files{}", u8::from(WORLD.get().files)));
                                let key = Key { font_id: font, focus: 1, ..Key::default() };
                                let mut geometry = Geometry { caption_visible: 1, text_visible: 1, ..Geometry::default() };
                                (geometry.caption.x, geometry.caption.y) = (1, 2);
                                (geometry.text.x, geometry.text.y) = (3, -4);
                                let page = ptr::slice_from_raw_parts(storage.cast::<u8>(), 16);
                                (!WORLD.get().no_copy).then_some(Self { key, geometry, page })
                            }
                            pub unsafe fn record(
                                &self, _: *mut crate::ui_plan::Plan, _: Rect, caption: impl FnOnce((i16, i16)) -> bool,
                            ) -> bool {
                                assert_eq!((self.key.font_id, self.key.focus), (17, 1));
                                assert_eq!((self.geometry.caption_visible, self.geometry.text_visible), (1, 1));
                                assert_eq!((self.geometry.text.x, self.geometry.text.y), (3, -4));
                                assert_eq!(&*self.page, &[42; 16]);
                                caption((self.geometry.caption.x, self.geometry.caption.y))
                            }
                        }
                    }
                }
                #[path = "/text.rs"]
                pub mod replay;
            }
        }
    }
}

#[no_mangle]
extern "C" fn xp_native_recorded_source() -> *const c_void {
    WORLD.get().source
}
unsafe extern "C" fn visit(context: Raw, _: Raw) {
    note("visit");
    *context.cast::<u32>() += 1;
}
const OUT: Raw = 0x40 as Raw;

unsafe fn menus() {
    use app::startup::replay::{menu::{self, Operands}, xp_native_simple_current};
    use xp_ui::{ffi::Paint, scene::{Refresh, Scene}};
    // The host record needs more commands than the three of the firmware.
    const SLOTS: usize = (size_of::<app::presentation_source::Source>()
        + size_of::<app::scene::list::memo::Memo>() + size_of::<Operands>() + 2 * size_of::<usize>())
        .div_ceil(size_of::<Command>());
    let paint: Paint = std::mem::zeroed();
    let app = app::app().unwrap();
    let labels = [c"A", c"B", c"C", c"D", c"E", c"F"].map(|l| l.as_ptr());
    let root = Operands {
        network: None,
        labels,
    };
    let network = Operands {
        network: Some(app::network_modes::ModeRows),
        labels: [ptr::null(); 6],
    };
    let rows = [0x8000_0001, 21, 24, 0x8000_0002];
    let net = [1000, 1, 4, 1001];
    let scene = |commands: &'static [Command], refresh| Scene {
        commands, text: &[], interactions: &[], generation: 1, refresh,
    };
    for spare in 0..SLOTS + 3 {
        for (operands, ids) in [(root, rows), (network, net)] {
            let arena = Box::leak(Box::new(commands::<16>(&ids)));
            let at = arena.as_mut_ptr();
            let used = std::slice::from_raw_parts(at, 5);
            world(|w| w.source = ptr::null());
            let shown = menu::present(app, &scene(used, Refresh::Fast), operands, (at.add(5), spare), &paint).unwrap();
            let name = if operands.network.is_none() {
                "Settings root"
            } else {
                "Network modes"
            };
            let cut = if operands.network.is_none() && spare > SLOTS {
                " cut"
            } else {
                ""
            };
            let picture = if operands.network.is_none() {
                format!("prepare Standard None|[Settings 1.0 70%{cut}]|F|icon 105 scene|(Back,Select,Up,Down)")
            } else {
                "space 1322569422|prepare Standard None|[Transfer - 70%]|Join|icon 200|(Back,Select,Up,Down)".into()
            };
            assert_eq!(log(), picture);
            drop(shown);
            let kept = spare >= SLOTS;
            assert_eq!(log(), format!("{name} {}", if kept { "published" } else { "shown" }), "{spare} spare commands");
            let slot: Raw = at.add(5).cast();
            assert_eq!(xp_native_simple_current(slot), kept);
            if !kept {
                assert!(at.add(5).read() == Command::default());
                continue;
            }
            let source = &*slot.cast::<app::presentation_source::Source>();
            // The battery changes. A replay repeats the shown header and has no cut.
            world(|w| w.battery = 12);
            let picture = picture.split_once("None|").unwrap().1.replace(" cut", "");
            let space = if operands.network.is_none() {
                ""
            } else {
                "space 1322569422|"
            };
            let mut calls = 0u32;
            let context: Raw = ptr::from_mut(&mut calls).cast();
            assert!(!(source.replay)(slot, None, ptr::null_mut(), ptr::null_mut(), false));
            assert!(!(source.replay)(slot, Some(visit), context, OUT, false) && log().is_empty());
            assert!((source.replay)(slot, Some(visit), context, ptr::null_mut(), false) && calls == 1);
            assert_eq!(log(), format!("{space}again Standard 9|{picture}|visit"));
            assert!((source.replay)(slot, None, ptr::null_mut(), OUT, true));
            assert_eq!(log(), format!("copy Standard Now|{picture}"));
            // A refused copy falls back to one frozen picture, and so does a covered menu.
            world(|w| w.no_copy = true);
            assert!((source.replay)(slot, None, ptr::null_mut(), OUT, true));
            let frozen = format!("{space}again Standard 9|{picture}|give 64");
            assert_eq!(log(), format!("copy Standard Now|{frozen}"));
            world(|w| (w.no_copy, w.source) = (false, ptr::null()));
            assert!((source.replay)(slot, None, ptr::null_mut(), OUT, true));
            assert_eq!(log(), frozen);
            world(|w| w.changed = true);
            assert!(!(source.replay)(slot, Some(visit), context, ptr::null_mut(), false) && calls == 1);
            world(|w| w.changed = false);
            log();
            if operands.network.is_none() {
                assert!(cut.is_empty() == (at.add(4 + spare).read().text_len == 0));
            } else {
                let mut copy = commands::<5>(&net);
                assert!(menu::freeze_network(
                    app,
                    menu::memo(slot),
                    app::network_modes::ModeRows,
                    &copy,
                    OUT
                )
                .is_ok());
                assert_eq!(log(), format!("{space}again Standard 9|{picture}|give 64"));
                copy[1].generation = 2;
                assert!(menu::freeze_network(
                    app,
                    menu::memo(slot),
                    app::network_modes::ModeRows,
                    &copy,
                    OUT
                )
                .is_err());
                assert!(menu::freeze_network(
                    app,
                    menu::memo(slot),
                    app::network_modes::ModeRows,
                    &copy[..4],
                    OUT
                )
                .is_err());
                log();
            }
            world(|w| w.battery = 70);
        }
    }
    // The cut belongs to one translation and to a complete picture.
    let arena = Box::leak(Box::new(commands::<16>(&rows)));
    let at = arena.as_mut_ptr();
    let used = std::slice::from_raw_parts(at, 5);
    let cut = at.add(5 + SLOTS + 1);
    let mut show = |len, title| {
        (*cut).text_len = len;
        world(|w| w.title = title);
        drop(menu::present(app, &scene(used, Refresh::Fast), root, (at.add(5), SLOTS + 2), &paint));
        log();
        ((*cut).text_len, (*cut).generation, (*cut).resource == display_storage::translation_key(title.as_ptr().addr()))
    };
    assert_eq!(show(8, c"Settings"), (3, 7, true));
    assert_eq!(show(8, c"Settings"), (8, 7, true));
    assert_eq!(show(8, c"Einstellungen"), (3, 7, true));
    world(|w| w.partial = true);
    assert_eq!(show(8, c"Einstellungen"), (0, 7, true));
    world(|w| (w.partial, w.sd_title) = (false, false));
    assert_eq!(show(8, c"Settings"), (8, 7, false));
    world(|w| w.sd_title = true);
    // Commands of another arena, a refused frame and a picture without a refresh.
    drop(menu::present(app, &scene(used, Refresh::Fast), root, (at.add(6), SLOTS), &paint));
    assert!(log().ends_with("Settings root shown"));
    world(|w| w.refuse = true);
    drop(menu::present(app, &scene(used, Refresh::Fast), root, (at.add(5), SLOTS), &paint));
    assert_eq!(log(), "prepare Standard None|buffered");
    world(|w| w.refuse = false);
    drop(menu::present(app, &scene(used, Refresh::None), root, (at.add(5), SLOTS), &paint));
    assert_eq!(log(), "buffered");
}

unsafe fn painted() {
    use app::settings::{recorded, PaintedList, RemapCaptions, SceneView};
    use app::{presentation_source::Source, status_preview::Preview};
    let app = app::app().unwrap();
    let mut rows: [xp_ui::settings::settings_ffi::DataRow; 2] = std::mem::zeroed();
    rows[0].label = c"One".as_ptr();
    rows[0].subtitle = c"Sub".as_ptr();
    rows[1].label = c"Two".as_ptr();
    rows[1].value = c"On".as_ptr();
    rows[1].icon = 3;
    let captions = RemapCaptions { labels: [c"Prompt".as_ptr(), c"Help".as_ptr(), ptr::null(), ptr::null()] };
    let ids = [0x8000_0001, 1, 2, 5, 7, 8, 0x8000_0002];
    for (kind, digits) in [("BleSettings", false), ("Settings", false), ("StatusBarSettings", false),
                           ("StatusBarSettings", true), ("Remap", false)] {
        for capacity in 8u16..15 {
            let preview = kind == "StatusBarSettings";
            let remap = kind == "Remap";
            let mut arena = commands::<20>(&ids);
            if preview {
                arena[7] = command(Kind::TextHandle, 0x8000_0003);
            } else if remap {
                arena[6] = command(Kind::TextHandle, 0x8000_0004);
                arena[5] = command(Kind::TextHandle, 0x8000_0005);
            }
            let mut sample = Preview { digits };
            let mut list = PaintedList {
                commands: arena.as_mut_ptr(),
                rows: rows.as_ptr(),
                title: c"List".as_ptr(),
                trailing: ptr::null(),
                footer: [c"a", c"b", c"c", c"d"].map(|l| l.as_ptr()),
                capacity,
                count: 2,
                section: u8::from(kind == "Settings"),
                remap_captions: if remap { &captions } else { ptr::null() },
                preview: if preview { &mut sample } else { ptr::null_mut() },
            };
            let view = SceneView { commands: arena.as_ptr(), command_count: 8, ..std::mem::zeroed() };
            world(|w| (w.source, w.battery) = (ptr::null(), 70));
            let mut owner = app::settings::painted::Arena {
                start: arena.as_mut_ptr(), capacity, bytes: size_of_val(&arena),
            };
            // A foreign prefix or a short native extension is refused before a draw or write.
            let mut wrong = std::ptr::read(&view);
            wrong.commands = arena.as_ptr().wrapping_add(1);
            assert!(recorded::prepare(app, &mut list, &wrong, &mut owner).is_none());
            if capacity >= 10 {
                owner.bytes = usize::from(capacity) * size_of::<Command>();
                assert!(recorded::prepare(app, &mut list, &view, &mut owner).is_none());
                owner.bytes = size_of_val(&arena);
            }
            assert!(log().is_empty());
            let upload = recorded::prepare(app, &mut list, &view, &mut owner).unwrap();
            let kept = capacity >= 10;
            let underlay = if kind == "Settings" { "Settings" } else { "Standard" };
            let window = if kept && !preview { "Popups" } else { "None" };
            let footer = if remap { "(a,b,c,d)=" } else { "(d,c,b,a)=" };
            let middle = if remap { "caption Help true|caption Prompt false|" } else { "On|icon 102|" };
            let rest = format!("|One|Sub|Two|{middle}");
            let first = if preview {
                format!("prepare Standard None|preview reset|[List - 70%]{rest}line (5, 6) Preview|preview live|\
                         preview sample|renew")
            } else {
                format!("prepare {underlay} {window}|[List - 70%]{rest}{footer}")
            };
            assert_eq!(log(), first, "{kind} {capacity}");
            upload.finish();
            let name = if remap { "BleSettings" } else { kind };
            assert_eq!(log(), format!("{name} {}", if kept { "published" } else { "shown" }));
            if !kept {
                assert!(WORLD.get().source.is_null());
                continue;
            }
            let slot = arena.as_mut_ptr().add(usize::from(capacity)).cast::<Source>();
            assert!(WORLD.get().source == slot.cast_const().cast());
            let owner: Raw = ptr::from_mut(&mut list).cast();
            assert!((*slot).owner == owner);
            world(|w| w.battery = 12);
            let last = if preview { "line (7, 8) Preview|preview saved".into() } else { footer.to_string() };
            let picture = format!("[List - 70%]{rest}{last}");
            let below = if digits { "StatusDigits" } else { underlay };
            let copied = if digits { "StatusDigits" } else { "Standard" };
            let mut calls = 0u32;
            let context: Raw = ptr::from_mut(&mut calls).cast();
            let replay = (*slot).replay;
            assert!(replay(owner, Some(visit), context, ptr::null_mut(), false) && calls == 1);
            assert_eq!(log(), format!("again {below} 9|{picture}|visit"));
            assert!(replay(owner, None, ptr::null_mut(), OUT, true));
            assert_eq!(log(), format!("copy {copied} Now|{picture}"));
            assert!(recorded::parent(slot.cast()) == slot.cast());
            // A source that belongs to another list or to another kind of screen.
            let mut other = std::ptr::read(&list);
            assert!(!replay(ptr::from_mut(&mut other).cast(), Some(visit), context, ptr::null_mut(), false));
            unsafe extern "C" fn foreign(_: Raw, _: app::presentation_source::Use, _: Raw, _: Raw, _: bool) -> bool {
                unreachable!()
            }
            (*slot).replay = foreign;
            assert!(!replay(owner, Some(visit), context, ptr::null_mut(), false) && recorded::parent(slot.cast()).is_null());
            (*slot).replay = replay;
            // The list below a dialog is no longer the source of the screen.
            world(|w| w.source = ptr::null());
            assert!(!replay(owner, Some(visit), context, ptr::null_mut(), false) && calls == 1 && log().is_empty());
            assert!(recorded::capture(slot.cast(), OUT));
            assert_eq!(log(), format!("copy {copied} Now|{picture}"));
            assert!(!recorded::capture(ptr::null(), OUT));
        }
    }
}

unsafe fn wifi() {
    use app::wifi::{replay, SceneView, Wifi};
    let app = app::app().unwrap();
    let picture = |text, battery| {
        format!("[Wi-Fi {text} {battery}%]|caption MAC false|caption Legend true|{text} 2|(Back,Join,,)")
    };
    for (snapshot, complete) in [(true, true), (true, false), (false, true)] {
        let wifi = Wifi {
            hits: [5; 32].into(),
            commands: commands::<6>(&[1, 2, 3, 5, 6]).to_vec(),
            live: Cell::new("old"),
            kept: Cell::new(None),
            snapshot,
        };
        let view = SceneView { commands: wifi.commands.as_ptr(), command_count: 6, ..std::mem::zeroed() };
        world(|w| (w.source, w.battery, w.complete) = (ptr::null(), 70, complete));
        let shown = replay::prepare(app, &wifi, &view).unwrap();
        assert_eq!(log(), format!("prepare Standard None|{}|keep text", picture("old", 70)));
        assert_eq!(*wifi.hits.get(), [5; 32], "The model has not read the hits yet");
        drop(shown);
        let kept = snapshot && complete;
        assert_eq!(log(), format!("Wi-Fi {}", if kept { "published" } else { "shown" }));
        let owner: Raw = ptr::from_ref(&wifi).cast_mut().cast();
        let mut calls = 0u32;
        let context: Raw = ptr::from_mut(&mut calls).cast();
        let again = replay::xp_wifi_replay;
        wifi.live.set("new");
        world(|w| w.battery = 12);
        assert_eq!(again(owner, Some(visit), context, ptr::null_mut(), false), kept);
        if !kept {
            assert!(calls == 0 && log().is_empty());
            continue;
        }
        assert_eq!(log(), format!("again Standard 9|{}|visit", picture("old", 70)));
        assert!(again(owner, None, ptr::null_mut(), OUT, false));
        assert_eq!(log(), format!("again Standard 9|{}|give 64", picture("old", 70)));
        assert!(again(owner, None, ptr::null_mut(), OUT, true));
        assert_eq!(log(), format!("copy Standard Later|{}", picture("old", 70)));
        world(|w| w.no_copy = true);
        assert!(!again(owner, None, ptr::null_mut(), OUT, true));
        assert_eq!(log(), "copy Standard Later");
        world(|w| w.no_copy = false);
        assert!(!again(owner, None, ptr::null_mut(), ptr::null_mut(), false));
        assert!(!again(ptr::null_mut(), Some(visit), context, ptr::null_mut(), false));
        let memo = &(*replay::slot(&wifi)).memo;
        let rebuilt = commands::<6>(&[1, 2, 3, 5, 6]);
        assert!(replay::freeze(&wifi, &wifi.kept_text(), memo, &rebuilt, OUT).is_ok());
        assert_eq!(log(), format!("again Standard 9|{}|give 64", picture("old", 70)));
        assert!(replay::freeze(&wifi, &wifi.kept_text(), memo, &rebuilt[..5], OUT).is_err());
        world(|w| w.source = ptr::null());
        assert!(!again(owner, Some(visit), context, ptr::null_mut(), false) && log().is_empty());
    }
    // The first picture leaves out a text that does not fit. A replay refuses it.
    let wifi = Wifi {
        hits: [5; 32].into(),
        commands: commands::<2>(&[9]).to_vec(),
        live: Cell::new("old"),
        kept: Cell::new(None),
        snapshot: true,
    };
    let view = SceneView { commands: wifi.commands.as_ptr(), command_count: 2, ..std::mem::zeroed() };
    world(|w| w.complete = true);
    drop(replay::prepare(app, &wifi, &view).unwrap());
    assert_eq!(log(), "prepare Standard None|nothing|keep text|Wi-Fi published");
    assert!(!replay::xp_wifi_replay(ptr::from_ref(&wifi).cast_mut().cast(), None, ptr::null_mut(), OUT, false));
    world(|w| w.refuse = true);
    assert!(replay::prepare(app, &wifi, &view).is_none());
    world(|w| w.refuse = false);
    log();
}

unsafe fn text() {
    use app::epub::children::text::{replay, Frame, Layout, Owner, Theme};
    use xp_ui::ffi::SceneView;
    const PICTURE: &str = "[Text - 70% theme]|Row|line (1, 2) Sample|(Back,Select,Up,Down)";
    for complete in [true, false] {
        let list = commands::<5>(&[0x8000_0001, 1, 0x8000_0020, 0x8000_0002]).to_vec();
        let view = SceneView { commands: list.as_ptr(), command_count: 5, ..std::mem::zeroed() };
        let owner = Owner {
            frame: Frame {
                commands: list,
                layout: Layout { preview_padding: 4, theme: Theme { spacing: 2 } },
                caption: *b"Sample\0\0",
            }.into(),
            scratch: std::mem::MaybeUninit::new([6u64; 32]).into(),
            native: [0x2a2a2a2a; 4].into(),
            hits: Cell::new(0),
            generation: Cell::new(1),
        };
        world(|w| (w.source, w.battery, w.complete) = (ptr::null(), 70, complete));
        assert!(replay::show(&owner, 17, &view));
        let state = if complete { "published" } else { "shown" };
        assert_eq!(log(), format!("page 17 files0|prepare Standard None|{PICTURE}|hits|TextSettings {state}"));
        assert_eq!(owner.hits.get(), 6);
        let raw: Raw = ptr::from_ref(&owner).cast_mut().cast();
        let mut calls = 0u32;
        let context: Raw = ptr::from_mut(&mut calls).cast();
        let again = replay::xp_text_settings_replay;
        world(|w| (w.battery, w.sd_title) = (12, false));
        assert_eq!(again(raw, Some(visit), context, ptr::null_mut(), false), complete);
        if !complete {
            assert!(log().is_empty());
            continue;
        }
        assert_eq!(log(), format!("page 17 files1|again Standard 9|{PICTURE}|visit"));
        assert!(!WORLD.get().files);
        assert!(again(raw, None, ptr::null_mut(), OUT, false));
        assert_eq!(log(), format!("page 17 files1|again Standard 9|{PICTURE}|give 64"));
        assert!(again(raw, None, ptr::null_mut(), OUT, true));
        assert_eq!(log(), format!("page 17 files1|copy Standard Reader|{PICTURE}"),
                   "Transparent sleep needs repeatable rows after the message, not a fixed frame");
        assert!(!again(raw, Some(visit), context, OUT, false) && !again(raw, None, context, ptr::null_mut(), false));
        world(|w| w.sd_title = true);
        assert!(again(raw, None, context, OUT, true));
        assert_eq!(log(), format!("page 17 files1|copy Standard ReaderPreview|{PICTURE}"));
        // A stale live handle must be rejected before assigning the local generation.
        (*owner.frame.get()).commands.as_mut_slice()[1].generation = 2;
        assert!(!again(raw, None, context, OUT, true));
        assert_eq!(log(), "page 17 files1|again Standard 9");
        (*owner.frame.get()).commands.as_mut_slice()[1].generation = 1;
        world(|w| w.changed = true);
        assert!(!again(raw, None, context, OUT, true));
        assert_eq!(log(), "page 17 files1|copy Standard ReaderPreview|page 17 files1");
        world(|w| w.changed = false);
        owner.generation.set(2);
        for c in &mut (*owner.frame.get()).commands.as_mut_slice()[1..] {
            c.generation = 2;
        }
        assert!(again(raw, None, context, OUT, true));
        assert_eq!(log(), format!("page 17 files1|copy Standard ReaderPreview|{PICTURE}"));
        for (size, prefix) in [(5 * size_of::<Command>(), ""),
                               (8 + 16 + 6, "page 17 files1|copy Standard ReaderPreview|[Text - 70% theme]|Row|")] {
            REFUSE.set(size);
            assert!(again(raw, None, context, OUT, true));
            assert_eq!(REFUSE.get(), 0);
            assert_eq!(log(), format!("{prefix}page 17 files1|again Standard 9|{PICTURE}|give 64"));
            assert!(!WORLD.get().files);
        }
        // There is no memory for the page.
        world(|w| w.no_copy = true);
        assert!(!again(raw, Some(visit), context, ptr::null_mut(), false) && calls == 1);
        assert_eq!(log(), "page 17 files1|TXT: Cannot build text preview page");
        assert!(!replay::show(&owner, 17, &view));
        assert_eq!(log(), "page 17 files0|TXT: Cannot build text preview page");
        world(|w| (w.no_copy, w.source) = (false, ptr::null()));
        assert!(!again(raw, Some(visit), context, ptr::null_mut(), false) && log().is_empty());

        use app::epub::children::text::text_settings::preview::Preview;
        let mut bytes = Vec::new();
        let words = {
            let preview = Preview::layout(owner.native.get().cast(), 17, Rect::default(), 4, 2).unwrap();
            preview.save(b"Sample", &mut bytes).unwrap()
        };
        assert_eq!(log(), "page 17 files0");
        drop(owner);
        let (page, caption) = Preview::saved(words, &bytes).unwrap();
        assert!(page.record(&mut ui_plan::Plan, Rect::default(), |at| at == (1, 2) && caption == b"Sample"));
        assert!(Preview::saved(words, &bytes[..7]).is_none());
        assert!(Preview::saved(words, &bytes[..9]).is_none());
    }
}

fn main() {
    unsafe {
        menus();
        painted();
        wifi();
        text();
    }
    println!("Matched the records of Settings, the transfer menu, Wi-Fi and Text Settings");
}
