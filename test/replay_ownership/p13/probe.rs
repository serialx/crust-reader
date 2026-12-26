//! The real shown_list.rs, details/page/replay.rs and DetailsSurface.cpp. The list frame
//! records into a log.
#![allow(dead_code, improper_ctypes, static_mut_refs)]
extern crate self as xp_core;
extern crate self as xp_ui;
mod scene;
use std::cell::RefCell;

pub mod glyph {
    #[derive(Debug)]
    pub struct Clip {
        pub left: i32,
        pub top: i32,
        pub right: i32,
        pub bottom: i32,
    }
}
pub mod i18n {
    pub mod ids {
        pub const STR_BACK: u32 = 0;
        pub const STR_DETAILS: u32 = 1;
    }
}
mod font_registry {
    pub struct Owner;
}
mod font_runtime {
    pub unsafe fn end(owner: *const crate::font_registry::Owner) {
        assert!(!owner.is_null());
        crate::WORLD.scans -= 1;
        crate::note("end".into());
    }
}
mod ui_plan {
    use crate::{
        glyph::Clip,
        note,
        scene::{Command, Rect},
    };
    pub struct Image {
        pub bits: *const u8,
        pub rect: Rect,
        pub width: u16,
        pub height: u16,
        pub mode: u8,
        pub rotation: u8,
        pub flags: u8,
    }
    pub unsafe fn xp_ui_plan_image(_: &mut Plan, i: &Image, c: Clip, turn: u8, _: bool) {
        let bits = core::slice::from_raw_parts(i.bits, i.width as usize / 8 * i.height as usize);
        let r = i.rect;
        assert_eq!((c.right, c.bottom, turn), (792, 528, 3));
        assert_eq!((i.width, i.height), (r.w as u16, r.h as u16));
        // Every row of the crop has its own number.
        assert!(bits
            .chunks(i.width as usize / 8)
            .zip(r.y as u8..)
            .all(|(row, y)| row.iter().all(|&byte| byte == y)));
        note(format!("image({},{},{},{})", r.x, r.y, r.w, r.h));
    }
    pub fn xp_ui_plan_ready(_: &Plan) -> bool {
        true
    }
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
    static RUST_PLACEHOLDERS: std::cell::Cell<i32> = const { std::cell::Cell::new(0) };
    static LOG: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
}
fn note(text: String) {
    LOG.with(|log| log.borrow_mut().push(text));
}
fn taken() -> String {
    LOG.with(|log| log.take()).join(" ")
}
/// What the fake frame, the panel and the font scan answer.
struct World {
    refuse: bool,
    refuse_scan: bool,
    window: bool,
    current: *const core::ffi::c_void,
    displayed: *const core::ffi::c_void,
    scans: i32,
}
static mut WORLD: World = World {
    refuse: false,
    refuse_scan: false,
    window: false,
    current: core::ptr::null(),
    displayed: core::ptr::null(),
    scans: 0,
};

mod app {
    pub extern crate alloc;
    pub mod icons {
        pub fn placeholder_on(r: crate::scene::Rect, plan: *mut core::ffi::c_void) {
            assert!(!plan.is_null());
            assert_eq!((r.x, r.y, r.w, r.h), (9, 2, 40, 30));
            crate::RUST_PLACEHOLDERS.with(|count| count.set(count.get() + 1));
        }
    }
    pub struct Resources;
    impl Resources {
        pub fn translate(&self, id: u32) -> abi::Text {
            abi::Text::from_bytes([&b"Back"[..], b"Details"][id as usize])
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
        #[repr(C)]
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
    pub mod preview_page {
        use crate::{glyph::Clip, note, scene::Rect, ui_plan::Plan};
        pub unsafe fn xp_ui_plan_page_source(
            _: &mut Plan,
            data: *const u8,
            len: usize,
            font: i32,
            x: i32,
            y: i32,
            _: Rect,
            area: Clip,
            _: u8,
        ) -> bool {
            assert_eq!(crate::WORLD.scans, 1);
            let text = core::str::from_utf8(core::slice::from_raw_parts(data, len)).unwrap();
            note(format!("page({text},{font},{x},{y},{})", area.bottom));
            true
        }
    }
    pub mod epub {
        pub mod book_owner {
            pub use crate::app::scene::list::log;
        }
        pub mod details {
            use crate::{font_registry::Owner, note, scene::Rect, WORLD};
            pub unsafe fn xp_details_paint(
                _: *const u8,
                len: usize,
                _: Rect,
                font: i32,
                frame: *mut *const Owner,
            ) -> bool {
                assert_eq!(len, 4);
                note(format!("scan({font})"));
                if WORLD.refuse_scan {
                    return false;
                }
                static OWNER: Owner = Owner;
                *frame = &OWNER;
                WORLD.scans += 1;
                true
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
    pub mod page {
        use super::alloc;
        use super::{abi, App};
        use crate::scene::{Command, Rect};
        use alloc::vec::Vec;
        use core::{ffi::c_void, mem::MaybeUninit, ptr};
        use xp_core::i18n::ids::STR_DETAILS;
        const COMMANDS: u16 = 23;
        #[path = "../../replay.rs"]
        pub mod replay;
    }
}

type Raw = *mut core::ffi::c_void;
extern "C" {
    static mut deny: i32;
    static mut attempts: i32;
    static mut removed: i32;
    static mut placeholders: i32;
    static mut brokenImage: bool;
    fn xp_native_details_surface(cover: app::abi::Text, temporary: bool) -> Raw;
    fn xp_native_details_pages(surface: Raw) -> Raw;
    fn xp_native_details_first(surface: Raw);
    fn xp_native_details_drop(surface: Raw);
    #[link_name = "_Z16takeDetailsCoverv"]
    fn cover_taken() -> bool;
}
unsafe extern "C" fn visit(_: Raw, _: Raw) {}
/// p36 runs the shipping function.
#[no_mangle]
unsafe extern "C" fn xp_native_menu_forget(commands: *const scene::Command, count: usize) {
    if (commands..commands.add(count)).contains(&WORLD.current.cast()) {
        WORLD.current = core::ptr::null();
    }
}

/// One page of the activity: header, cover or HTML, two labels and the footer.
struct Page {
    surface: Raw,
    labels: [Vec<u8>; 12],
    commands: Vec<scene::Command>,
    record: core::mem::MaybeUninit<app::page::replay::Record>,
}
impl Page {
    unsafe fn new(cover: &[u8], temporary: bool, resource: u32) -> Self {
        let mut labels: [Vec<u8>; 12] = Default::default();
        for (i, label) in labels.iter_mut().enumerate() {
            *label = format!("l{i}\0").into_bytes();
        }
        let command = |resource, y| scene::Command {
            resource,
            generation: 1,
            font: 5,
            rect: scene::Rect {
                x: 9,
                y,
                w: 40,
                h: 30,
            },
            ..Default::default()
        };
        let commands = [0, 1000, resource, 1, 16, 25, 1001].into_iter().zip(0..);
        Self {
            surface: xp_native_details_surface(app::abi::Text::from_bytes(cover), temporary),
            labels,
            commands: commands.map(|(r, y)| command(r, y)).collect(),
            record: core::mem::MaybeUninit::uninit(),
        }
    }
    fn record(&mut self) -> Raw {
        self.record.as_mut_ptr().cast()
    }
    /// The live path of `Page::paint`.
    unsafe fn show(&mut self) -> bool {
        use app::page::replay;
        replay::forget(self.record().cast());
        let labels = core::array::from_fn(|i| self.labels[i].as_ptr());
        let operands = replay::Operands::new(self.surface, labels);
        let Some(shown) = replay::show(app::app().unwrap(), &operands, &self.commands) else {
            return false;
        };
        note("refresh".into());
        let commands = self.commands.as_ptr();
        shown.finish(self.record().cast(), self.surface, operands, commands);
        true
    }
    unsafe fn replay(&mut self, visitor: bool, out: Raw, repeat: bool) -> bool {
        let source = &*self.record().cast::<app::presentation_source::Source>();
        let visitor: app::presentation_source::Use = visitor.then_some(visit as _);
        (source.replay)(source.owner, visitor, core::ptr::null_mut(), out, repeat)
    }
    /// The activity ends. Its memory is written over.
    unsafe fn end(mut self) {
        app::page::replay::forget(self.record().cast());
        xp_native_details_drop(self.surface);
        self.labels.iter_mut().for_each(|label| label.fill(b'#'));
        self.commands.fill(scene::Command::default());
        drop(self);
    }
}

fn main() {
    use app::scene::list::sleep_copy;
    let null = core::ptr::null_mut::<core::ffi::c_void>();
    let mut copy = null;
    let out = (&raw mut copy).cast::<core::ffi::c_void>();
    let leaves = |body: &str| format!("[l1|-|true] {body} l0 l2 l11 <Back|l10||Details|false>");
    unsafe {
        let world = &raw mut WORLD;
        // Without a cover there is a placeholder. A visit, rows and a copy repeat it.
        let mut page = Page::new(b"", false, 1002);
        let plain = leaves("clip(2)");
        assert!(page.show());
        assert_eq!(taken(), format!("{plain} refresh shown(Details)"));
        assert!(page.replay(true, null, false) && page.replay(false, out, false));
        assert_eq!(taken(), format!("again {plain} lend again {plain} lend"));
        assert!(page.replay(false, out, true));
        assert_eq!(placeholders + RUST_PLACEHOLDERS.get(), 4);
        assert_eq!(taken(), format!("copy(Now) again {plain}"));
        sleep_copy::release(copy);
        // Refused: two or no targets, no slot, no other button text, an unknown handle.
        assert!(!page.replay(true, out, false) && !page.replay(false, null, false));
        page.labels[9][0] = 0;
        assert!(page.replay(true, null, false));
        assert!(taken().ends_with("<Back|l10|||false> lend"));
        page.commands[2].resource = 26;
        assert!(!page.replay(true, null, false) && !page.replay(false, out, true));
        assert!(!page.show() && (*world).current.is_null());
        assert!(!page.replay(true, null, false));
        page.end();
        taken();

        // HTML: the live page can wait for its layout, a replay cannot.
        let mut page = Page::new(b"", false, 1003);
        assert!(page.show());
        assert_eq!(
            taken(),
            format!("{} refresh shown(Details)", leaves("nothing"))
        );
        assert!(!page.replay(true, null, false) && !page.replay(false, out, true));
        xp_native_details_pages(page.surface);
        xp_native_details_first(page.surface);
        taken();
        let html = leaves("page(body,5,9,2,32)");
        assert!(page.show());
        // The scan ends after the refresh.
        assert_eq!(
            taken(),
            format!("scan(5) {html} refresh shown(Details) end")
        );
        assert!(page.replay(true, null, false));
        assert_eq!(taken(), format!("scan(5) again {html} lend end"));
        assert!(page.replay(false, out, true));
        assert_eq!(taken(), format!("copy(Now) scan(5) again {html} end"));
        (*world).refuse_scan = true;
        assert!(!page.replay(true, null, false) && !page.replay(false, out, true));
        (*world).refuse_scan = false;
        assert!(page.replay(false, out, true));
        page.end();
        taken();
        let samples = app::scene::list::SAMPLES;
        assert!(sleep_copy::prepare(copy));
        assert_eq!(taken(), format!("scan(5) again {html} end"));
        assert_eq!(app::scene::list::SAMPLES, samples);
        sleep_copy::release(copy);
        assert_eq!((*world).scans, 0);

        // A cover is decoded once for each picture, in whole bytes of the panel.
        let image = leaves("image(8,2,48,30)");
        let mut page = Page::new(b"/public.png", true, 1002);
        assert!(!cover_taken());
        assert!(page.show() && page.replay(true, null, false));
        assert_eq!(
            taken(),
            format!("{image} refresh shown(Details) again {image} lend")
        );
        for size in [(0, 30), (129, 30), (40, 0), (40, 193)] {
            let old = page.commands[2].rect;
            (page.commands[2].rect.w, page.commands[2].rect.h) = size;
            assert!(!page.replay(true, null, false));
            page.commands[2].rect = old;
        }
        brokenImage = true;
        assert!(!page.replay(true, null, false) && !page.replay(false, out, true));
        brokenImage = false;
        // Each refused allocation leaves the page, the file and the next copy alone.
        attempts = 0;
        assert!(page.replay(false, out, true));
        sleep_copy::release(copy);
        let allocations = attempts;
        assert_eq!(allocations, 3);
        for denied in 1..=allocations {
            attempts = 0;
            deny = denied;
            assert!(!page.replay(false, out, true));
        }
        deny = 0;
        (*world).refuse = true;
        assert!(!page.replay(false, out, true));
        (*world).refuse = false;
        assert!(page.replay(false, out, true));
        // There is one loan of the file at a time. It outlives the page.
        let mut second = null;
        assert!(!page.replay(false, (&raw mut second).cast(), true) && second.is_null());
        assert!(page.replay(false, (&raw mut second).cast(), false));
        page.end();
        taken();
        assert!(cover_taken() && removed == 0);
        assert!(sleep_copy::prepare(copy));
        assert_eq!(taken(), format!("again {image}"));
        sleep_copy::release(copy);
        assert_eq!(removed, 1);

        // A page that ends without a copy keeps its file for the parent, and so does a
        // copy that ends first or a cover of the catalog cache.
        let mut page = Page::new(b"/public.png", true, 1002);
        assert!(!cover_taken() && page.show() && page.replay(false, out, true));
        sleep_copy::release(copy);
        page.end();
        assert!(!cover_taken());
        let mut page = Page::new(b"/public.png", false, 1002);
        assert!(page.show() && page.replay(false, out, true));
        page.end();
        assert!(!cover_taken());
        sleep_copy::release(copy);
        assert_eq!(removed, 1);
    }
    println!("Details picture: records, replays, copies, loans and refusals match");
}
