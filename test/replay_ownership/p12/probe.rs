// SAFETY(unsafe_code): This single-threaded host probe borrows its canvas and view until each replay returns. The mock lock guards the status loan.
//! The real shown_list.rs and updates/replay.rs. The list frame records into a log.
#![allow(dead_code, improper_ctypes, static_mut_refs)]
extern crate self as xp_ui;
mod scene;
use std::{cell::RefCell, ffi::CStr};

pub mod ffi {
    use crate::scene::{Command, Interaction};
    #[repr(C)]
    pub struct SceneView {
        pub commands: *const Command,
        pub text: *const u8,
        pub interactions: *const Interaction,
        pub generation: u32,
        pub command_count: u16,
        pub refresh: u8,
    }
    #[repr(C)]
    pub struct Buffer {
        pub commands: *mut Command,
        pub hits: *mut Interaction,
        pub command_capacity: u16,
        pub hit_capacity: u16,
    }
}
mod ui_plan {
    use crate::scene::{Command, Rect};
    use core::ffi::c_void;
    pub struct Plan;
    pub struct Recorder {
        pub context: *mut c_void,
        pub valid: Option<unsafe extern "C" fn(*mut c_void, u32, u32) -> bool>,
        pub resource: Option<
            unsafe extern "C" fn(*mut c_void, *mut Plan, &Command, Rect, *const u8, usize) -> bool,
        >,
        pub preview: *mut c_void,
    }
}
thread_local! {
    static LOG: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
}
fn note(text: String) {
    LOG.with(|log| log.borrow_mut().push(text));
}
fn taken() -> String {
    LOG.with(|log| log.take()).join(" ")
}
/// What the fake frame, the panel and the canvas answer.
struct World {
    refuse: bool,
    window: bool,
    current: *const core::ffi::c_void,
    displayed: *const core::ffi::c_void,
    depth: i32,
    lent: i32,
}
static mut WORLD: World = World {
    refuse: false,
    window: false,
    current: core::ptr::null(),
    displayed: core::ptr::null(),
    depth: 0,
    lent: 0,
};

mod app {
    pub mod buttons {
        pub fn map_labels(labels: &mut [*const u8; 4]) {
            labels.swap(0, 1);
        }
    }
    pub struct Resources;
    impl Resources {
        pub unsafe fn line_height(&self, font: i32) -> i32 {
            assert_eq!(font, 1322569422);
            20
        }
    }
    pub struct App {
        pub resources: Resources,
        pub epub: (),
    }
    static APP: App = App {
        resources: Resources,
        epub: (),
    };
    pub mod stable_owner {
        pub unsafe fn allocate<T>(_: impl FnOnce(*mut T)) -> Option<Box<T>> {
            unreachable!()
        }
    }
    pub fn app() -> Option<&'static App> {
        Some(&APP)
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
        }
    }
    pub mod epub {
        pub mod book_owner {
            pub mod log {
                pub fn with_tail(
                    epub: (),
                    level: u8,
                    tag: &[u8],
                    text: core::fmt::Arguments<'_>,
                    tail: &[u8],
                ) {
                    if tag == b"UI" {
                        assert_eq!(level, 0);
                        assert!(tail.is_empty());
                        crate::note(text.to_string());
                    } else {
                        crate::app::scene::list::log::with_tail(epub, level, tag, text, tail);
                    }
                }
            }
        }
        pub mod children {
            pub mod list {
                #[derive(Clone, Copy, Default, Debug, PartialEq)]
                pub struct HeaderSample(pub u8);
            }
        }
    }
    pub mod presentation_source {
        use crate::WORLD;
        use core::ffi::c_void;
        pub type Use = Option<unsafe extern "C" fn(*mut c_void, *mut c_void)>;
        pub type Replay =
            unsafe extern "C" fn(*mut c_void, Use, *mut c_void, *mut c_void, bool) -> bool;
        #[repr(C)]
        pub struct Source {
            pub owner: *mut c_void,
            pub replay: Replay,
        }
        pub unsafe fn xp_native_sleep_displayed() -> *const Source {
            WORLD.displayed.cast()
        }
    }
    pub mod startup {
        pub mod replay {
            pub unsafe fn xp_native_simple_current(slot: *mut core::ffi::c_void) -> bool {
                crate::WORLD.current == slot.cast_const()
            }
        }
    }
    pub mod scene {
        #[path = "../../list.rs"]
        pub mod list;
        #[path = "../../shown_list.rs"]
        pub mod shown_list;
        pub use list::kept_list;
        pub struct Painted<'a>(&'a ());
    }
    pub mod updates {
        use super::{abi, app, App};
        use crate::{
            ffi::{Buffer, SceneView},
            scene::Rect,
            WORLD,
        };
        use core::{
            ffi::{c_char, c_void, CStr},
            mem::{self, MaybeUninit},
        };
        type Raw = *mut c_void;
        pub struct Lock(Raw);
        unsafe fn xp_update_lock(_: Raw) {
            WORLD.depth += 1;
        }
        unsafe fn xp_update_unlock(_: Raw) {
            WORLD.depth -= 1;
        }
        type Content = crate::Canvas;
        use core::ptr;
        const PROGRESS: u32 = 0x8000_0003;
        include!("bar.rs");
        const OTA: u8 = 0;
        const SD: u8 = 1;
        const FONTS: u8 = 2;
        const CACHE: u8 = 3;
        #[path = "../../progress.rs"]
        pub mod progress;
        pub struct State {
            pub kind: u8,
            pub processed: u32,
            pub last_percent: u32,
        }
        include!("checks.rs");
        #[path = "../../replay.rs"]
        pub mod replay;

        pub fn repeats(kind: u8, processed: u32, last_percent: u32) -> bool {
            progress::repeat(&State {
                kind,
                processed,
                last_percent,
            })
        }
    }
}

// Model the view loan held between replay and the reset of status.
struct Loan;
impl Drop for Loan {
    fn drop(&mut self) {
        unsafe {
            assert_eq!(WORLD.depth, 1);
            assert_eq!(WORLD.lent, 1);
            WORLD.lent = 0;
        }
    }
}
struct Painting {
    kind: u8,
}
struct View {
    selected: i32,
    painting: Painting,
    status: Option<Loan>,
    footer: &'static CStr,
}
impl View {
    fn lend(&mut self, _: &()) {
        unsafe {
            assert_eq!(WORLD.depth, 1);
            assert_eq!(WORLD.lent, 0);
            WORLD.lent = 1;
        }
        self.status = Some(Loan);
    }
    fn text(&self, handle: u32) -> *const core::ffi::c_char {
        match handle {
            1 => c"row".as_ptr(),
            _ => core::ptr::null(),
        }
    }
    fn chrome(&self, _: &(), kind: u8, selected: i32) -> [*const core::ffi::c_char; 6] {
        assert_eq!(selected, 3);
        let first = if kind == 4 { self.footer } else { c"?" };
        // The fake button map exchanges the first two labels.
        [c"Fonts", c"Latin", c"b", first, c"", c"d"].map(CStr::as_ptr)
    }
}

/// UpdateCanvas: the commands and the words behind the input bank.
struct Canvas {
    commands: [scene::Command; 5],
    capacity: u16,
    words: [usize; 32],
    catalogue: (),
    view: View,
}
#[no_mangle]
unsafe extern "C" fn xp_update_loan(
    canvas: *mut Canvas,
    bank: *mut ffi::Buffer,
    replay: bool,
) -> *mut usize {
    let record = (&raw mut (*canvas).words).cast::<usize>();
    if replay {
        if WORLD.current != record.cast_const().cast() {
            return core::ptr::null_mut();
        }
    }
    bank.write(ffi::Buffer {
        commands: (&raw mut (*canvas).commands).cast(),
        hits: core::ptr::null_mut(),
        command_capacity: (*canvas).capacity,
        hit_capacity: 0,
    });
    record
}
#[no_mangle]
unsafe extern "C" fn xp_update_progress(
    kind: u8,
    bar: *const scene::Rect,
    line_height: i32,
) -> app::updates::progress::Metrics {
    assert_eq!(line_height, 20);
    note("bar".into());
    assert_eq!(kind, 2);
    let bar = *bar;
    app::updates::progress::Metrics {
        bar,
        found: true,
        width: bar.w,
        height: bar.y + bar.h,
        ..Default::default()
    }
}

unsafe extern "C" fn visit(_: *mut core::ffi::c_void, _: *mut core::ffi::c_void) {}

fn main() {
    use app::updates::{repeats, replay};
    for processed in [0, 1] {
        for percent in [100, 101] {
            let expected = [percent == 100, percent == 100, processed == 1, false];
            for (kind, expected) in expected.into_iter().enumerate() {
                assert_eq!(repeats(kind as u8, processed, percent), expected);
            }
        }
    }
    let mut canvas = Canvas {
        commands: [scene::Command::default(); 5],
        capacity: 5,
        words: [0; 32],
        catalogue: (),
        view: View {
            painting: Painting { kind: 2 },
            selected: 3,
            status: None,
            footer: c"Back",
        },
    };
    for (command, resource) in
        canvas
            .commands
            .iter_mut()
            .zip([0, 0x8000_0001, 0x8000_0003, 1, 0x8000_0002])
    {
        command.resource = resource;
        command.generation = 1;
    }
    canvas.commands[2].rect = scene::Rect {
        x: 0,
        y: 9,
        w: 8,
        h: 2,
    };
    canvas.commands[4].font = 4;
    let view = ffi::SceneView {
        commands: canvas.commands.as_ptr(),
        text: core::ptr::null(),
        interactions: core::ptr::null(),
        generation: 1,
        command_count: 5,
        refresh: 1,
    };
    let raw = (&raw mut canvas).cast::<core::ffi::c_void>();
    let words = unsafe { (&raw const (*raw.cast::<Canvas>()).words).cast::<core::ffi::c_void>() };
    let null = core::ptr::null_mut();
    const LEAVES: &str = "[Fonts|Latin|true] nothing row <Back|b||d|true>";
    unsafe {
        let world = &raw mut WORLD;
        // Another picture is on the panel, so there is no digest to compare with.
        assert_eq!(replay::previous(raw), 0);
        (*world).refuse = true;
        assert!(replay::install(raw, &view, 0).is_none() && (*world).current.is_null());
        assert_eq!(taken(), LEAVES);
        (*world).refuse = false;

        // The first picture has no window, but keeps the digest for the next one.
        let update = replay::install(raw, &view, 0).unwrap();
        assert_eq!(update.region.h, 0);
        update.finish(raw, "FontDownload");
        assert_eq!(
            taken(),
            format!("{LEAVES} Drawing progress bar: current=0, total=100, percent=0 bar window(9,0) shown(FontDownload)")
        );
        assert_eq!((*world).current, words);
        assert_eq!(replay::previous(raw), 7);
        (*world).window = true;
        let update = replay::install(raw, &view, 7).unwrap();
        assert_eq!((update.region.y, update.region.h), (9, 2));
        update.finish(raw, "FontDownload");
        taken();

        // A replay has the labels of the shown footer, not those of a later state.
        (*raw.cast::<Canvas>()).view.footer = c"Later";
        let source = &*words.cast::<app::presentation_source::Source>();
        assert_eq!(source.owner, raw);
        let mut rows = [0u8; 2];
        let out = (&raw mut rows).cast::<core::ffi::c_void>();
        assert!((source.replay)(raw, Some(visit), null, null, false));
        assert_eq!(taken(), format!("again {LEAVES} lend"));
        assert!((source.replay)(raw, None, null, out, false));
        assert_eq!(taken(), format!("again {LEAVES} lend"));
        assert!((source.replay)(raw, None, null, out, true));
        assert_eq!(taken(), format!("copy(Now) {LEAVES}"));
        assert!((*world).depth == 0 && (*world).lent == 0);

        // Refused: two or no targets, a bank that shrank, an unknown text, an old source.
        assert!(!(source.replay)(raw, Some(visit), null, out, false));
        assert!(!(source.replay)(raw, None, null, null, false));
        assert!(!(source.replay)(null, Some(visit), null, null, false));
        (*raw.cast::<Canvas>()).capacity = 4;
        assert!(!(source.replay)(raw, None, null, out, true));
        (*raw.cast::<Canvas>()).capacity = 5;
        assert_eq!(taken(), "");
        // Ordinary visits and detached reads validate the generation through
        // the recorder. The fake repeat-copy path only asks for leaves.
        (*raw.cast::<Canvas>()).commands[3].generation = 2;
        assert!(!(source.replay)(raw, Some(visit), null, null, false));
        assert!(!(source.replay)(raw, None, null, out, false));
        assert!((*world).depth == 0 && (*world).lent == 0);
        (*raw.cast::<Canvas>()).commands[3].generation = 1;
        (*raw.cast::<Canvas>()).commands[3].resource = 2;
        assert!(!(source.replay)(raw, None, null, out, true));
        assert!(!(source.replay)(raw, Some(visit), null, null, false));
        taken();
        (*raw.cast::<Canvas>()).commands[3].resource = 1;
        // The record may be at offset zero in Canvas. Use a distinct live object.
        assert_ne!(words, out.cast_const());
        (*world).current = out;
        assert!(!(source.replay)(raw, Some(visit), null, null, false));
        assert_eq!(taken(), "");
        assert!((*world).depth == 0 && (*world).lent == 0);
    }
    println!("Update binding: records, replays, copies and refusals match");
}
