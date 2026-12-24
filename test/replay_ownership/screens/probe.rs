//! The shipping owners of the six kept screens. Each stand-in list is one number, its operand.
#![allow(dead_code, unused_imports)]
extern crate alloc;
extern crate layer as _;
use std::{
    alloc::{GlobalAlloc, Layout, System},
    ffi::c_void,
    ptr,
};
type Raw = *mut c_void;

extern "C" {
    fn permit() -> bool;
    fn count(blocks: i32);
    fn gone(number: u32);
    fn lend_frame(number: u32) -> bool;
    fn lend_home(number: u32, out: Raw) -> bool;
    fn extra() -> u16;
    fn xp_native_sleep_orientation(value: u8);
    fn lend_rows(number: u32, receipt: *const c_void, out: Raw) -> bool;
    fn deliver_rows(rows: Raw, visit: app::scene::list::Use, context: Raw, out: Raw);
    fn shown_source() -> *const c_void;
    fn angle() -> u8;
}
/// Every allocation counts. The harness refuses one of them.
struct Counted;
unsafe impl GlobalAlloc for Counted {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        if permit() {
            count(1);
            System.alloc(layout)
        } else {
            ptr::null_mut()
        }
    }
    unsafe fn dealloc(&self, p: *mut u8, layout: Layout) {
        count(-1);
        System.dealloc(p, layout)
    }
}
#[global_allocator]
static HEAP: Counted = Counted;

/// Part of the operands of one screen. Its drop is the release of the screen.
pub struct Operand(pub u32);
impl Drop for Operand {
    fn drop(&mut self) {
        if self.0 != 0 {
            unsafe { gone(self.0) }
        }
        // A later use of the released memory shows.
        unsafe { ptr::write_volatile(&mut self.0, 0) }
    }
}

mod page_render {
    pub mod direct {
        pub struct Glyphs {
            pub orientation: u8,
        }
        pub struct Target {
            pub glyphs: Glyphs,
        }
        pub unsafe fn xp_native_render_target(out: *mut Target) {
            (*out).glyphs.orientation = crate::angle();
        }
    }
}

mod app {
    pub mod stable_owner {
        use alloc::{alloc::alloc, boxed::Box};
        use core::{alloc::Layout, ptr::NonNull};
        include!(concat!(env!("WORK"), "/allocate.rs"));
    }
    pub mod abi {
        #[derive(Clone, Copy)]
        pub struct Text(pub &'static [u8]);
        impl Text {
            pub fn from_terminated(text: &[u8]) -> Self {
                Self(unsafe { core::slice::from_raw_parts(text.as_ptr(), text.len() - 1) })
            }
            pub unsafe fn bytes(&self) -> Option<&[u8]> {
                (!self.0.is_empty()).then_some(self.0)
            }
        }
        pub struct Book {
            pub path: Text,
        }
        pub struct Resources {
            pub recent_missing: fn(&[u8]) -> u8,
        }
        impl Resources {
            pub unsafe fn translate(&self, _: u32) -> Text {
                Text(b"Home")
            }
        }
        pub struct Runtime;
    }
    pub mod resources {
        /// The allocations of resources.rs: Text.
        #[derive(Default)]
        pub struct Text(Vec<u8>);
        impl Text {
            pub fn assign_parts(&mut self, parts: &[&[u8]]) -> Result<(), std::collections::TryReserveError> {
                self.0.try_reserve_exact(parts.iter().map(|p| p.len()).sum::<usize>() + 1)?;
                parts.iter().for_each(|p| self.0.extend_from_slice(p));
                self.0.push(0);
                Ok(())
            }
            pub fn copy(bytes: &[u8]) -> Self {
                let mut text = Self::default();
                text.assign_parts(&[bytes]).unwrap();
                text
            }
            pub fn bytes(&self) -> &[u8] {
                self.0.split_last().map_or(&[], |(_, text)| text)
            }
            pub fn wire(&self) -> &[u8] {
                self.bytes()
            }
        }
        pub struct Recent {
            pub identity: super::home::Identity,
            pub cover: u32,
        }
        impl Recent {
            pub unsafe fn copy(book: &super::abi::Book) -> Option<Self> {
                let path = Text::copy(book.path.0);
                Some(Self { identity: super::home::Identity { path }, cover: 1 })
            }
        }
    }
    pub mod scene {
        pub mod list {
            type Raw = *mut core::ffi::c_void;
            pub type Rows = core::ffi::c_void;
            include!(concat!(env!("WORK"), "/types.rs"));
            /// Home has no option popup. p33 runs the shipping frame that it uses.
            pub mod memo {
                use super::{super::kept::{self, Head, Operations}, Raw, Use};
                #[derive(Clone, Copy)]
                pub struct Receipt {
                    pub commands: u16,
                }
                #[derive(Clone, Copy)]
                pub struct Memo {
                    pub receipt: Receipt,
                    pub signature: u32,
                    pub sample: Option<u8>,
                }
                pub struct Kept<T> {
                    pub memo: Memo,
                    pub operands: T,
                    orientation: u8,
                }
                pub unsafe fn keep<T>(memo: &Memo, operations: &'static Operations, operands: impl FnOnce() -> T) {
                    let orientation = crate::angle();
                    kept::keep(kept::Kept::allocate(operations, || Kept { memo: *memo, operands: operands(), orientation }))
                }
                pub unsafe fn lend<T>(
                    head: *mut Head, visit: Use, context: Raw, out: Raw, rebuild: unsafe fn(&Kept<T>, Raw) -> bool,
                ) -> bool {
                    let kept = kept::value::<Kept<T>>(head);
                    let current = crate::angle();
                    let mut rows = crate::app::epub::render::actions::DetachedRows::EMPTY;
                    crate::xp_native_sleep_orientation(kept.orientation);
                    let ready = rebuild(kept, (&raw mut rows).cast());
                    crate::xp_native_sleep_orientation(current);
                    ready && crate::app::epub::toolbar_bands::deliver(rows, visit, context, out)
                }
            }
            pub unsafe fn target() -> crate::page_render::direct::Target {
                let glyphs = crate::page_render::direct::Glyphs { orientation: crate::angle() };
                crate::page_render::direct::Target { glyphs }
            }
            pub mod layers {
                pub type Raw = *const core::ffi::c_void;
                pub trait Saved {
                    fn raw(&self) -> *const core::ffi::c_void;
                }
                pub enum Refusal {
                    Memory,
                }
                include!(concat!(env!("WORK"), "/layers.rs"));
                #[repr(C)]
                #[derive(Clone, Copy)]
                pub struct Popup {
                    operand: *const core::ffi::c_void,
                    value: i16,
                    kind: u8,
                }
                /// The receipt of the C++ part of the harness.
                #[repr(C)]
                #[derive(Clone, Copy)]
                pub struct Native {
                    source: [Raw; 2],
                    status: [u8; 14],
                    digest: u32,
                    pub commands: u16,
                    flags: u8,
                    popups: [Popup; 2],
                    popup_digest: u32,
                }
                /// The popups as the shipping copy reads them.
                #[derive(Clone, Copy)]
                pub struct Receipt {
                    native: Native,
                    pub commands: u16,
                    popups: [Option<Entry>; 2],
                }
                impl Receipt {
                    pub fn of(native: Native) -> Self {
                        let popups = native.popups.map(|p| match p.kind {
                            0 => None,
                            1 => Some(Entry::Message(p.operand.cast(), p.value)),
                            3 => Some(Entry::Options(p.operand, p.value)),
                            _ => unreachable!(),
                        });
                        Self { native, commands: native.commands, popups }
                    }
                    pub fn native(&self) -> Native {
                        let mut native = self.native;
                        for (popup, entry) in native.popups.iter_mut().zip(&self.popups) {
                            (popup.kind, popup.operand) = match *entry {
                                None => continue,
                                Some(Entry::Message(text, _)) => (1, text.cast()),
                                Some(Entry::Options(widget, _)) => (3, widget),
                                Some(Entry::Saved(copy, _)) => (5, copy),
                            };
                        }
                        native
                    }
                }
                pub struct Kept<S> {
                    pub receipt: Receipt,
                    _saved: [Option<S>; 2],
                }
            }
            /// p33 and list_frame run the shipping frame.
            pub mod layered {
                use super::{
                    super::super::epub::option_popup::layer as options,
                    layers::{Kept, Receipt, Refusal},
                    Raw,
                };
                include!(concat!(env!("WORK"), "/layered_keep.rs"));
                pub struct Again(pub u32);
                impl Again {
                    pub unsafe fn give(self, receipt: &Receipt, publish: bool, out: Raw) -> Result<(), Refusal> {
                        assert!(!publish);
                        let receipt = receipt.native();
                        crate::lend_rows(self.0, (&raw const receipt).cast(), out).then_some(()).ok_or(Refusal::Memory)
                    }
                }
            }
        }
        pub mod kept_list {
            use super::list::{self, Use};
            use crate::app::epub::{render::actions::DetachedRows as Detached, toolbar_bands::deliver};
            use core::ptr;
            type Raw = *mut core::ffi::c_void;
            struct Epub {
                render_orientation: unsafe extern "C" fn(u8),
            }
            struct App {
                epub: Epub,
            }
            fn app() -> Option<App> {
                Some(App { epub: Epub { render_orientation: crate::xp_native_sleep_orientation } })
            }
            include!(concat!(env!("WORK"), "/lend.rs"));
        }
        #[path = "/kept.rs"]
        pub mod kept;
    }
    pub mod files {
        pub mod presentation {
            pub struct Navigation<S> {
                pub key: S,
                pub operand: crate::Operand,
                pub window: Option<u32>,
            }
            impl<S> Navigation<S> {
                pub fn finish_loading(&mut self) {
                    assert_ne!(self.operand.0, 0);
                    self.window = None;
                }
            }
        }
        pub mod device {
            pub fn replay(
                nav: &mut super::presentation::Navigation<u32>,
                delivery: &mut crate::app::epub::children::displayed::Rebuild<'_>,
            ) -> bool {
                // The loading popup reads the listed rows. Later ones read the folder.
                let folder = nav.window.is_none() as u32 * 100;
                delivery.lend(nav.operand.0 + folder)
            }
        }
    }
    pub mod library_list {
        pub mod session {
            pub struct Navigation(pub crate::Operand);
            impl Navigation {
                pub fn replay(&mut self, delivery: &mut crate::app::epub::children::displayed::Rebuild<'_>) -> bool {
                    delivery.lend(self.0 .0)
                }
            }
        }
    }
    pub mod home_books {
        /// The recent books, in the order of the screen.
        pub unsafe fn visit_recents(
            _: &super::abi::Resources,
            visit: unsafe extern "C" fn(*mut core::ffi::c_void, *const super::abi::Book) -> u8,
            context: *mut core::ffi::c_void,
        ) {
            for path in super::home::BOOKS {
                if visit(context, &super::abi::Book { path: super::abi::Text(path) }) == 0 {
                    return;
                }
            }
        }
    }
    pub mod home {
        use super::{abi, resources::Text};
        use core::cell::UnsafeCell;
        use xp_ui::home::{activity::Geometry, HomeState};
        pub const BOOKS: [&[u8]; 3] = [b"/one.epub", b"/two.epub", b"/three.epub"];
        pub struct Identity {
            pub path: Text,
        }
        #[derive(Default)]
        pub struct Paint {
            pub snapshot: HomeState,
            pub covers: Vec<u32>,
        }
        #[derive(Default)]
        pub struct Frame {
            pub paint: Paint,
        }
        pub struct Home {
            pub slot: *const core::ffi::c_void,
            pub shown: bands::Slot,
            pub released: core::cell::Cell<bool>,
            pub services: &'static abi::Resources,
            pub runtime: &'static abi::Runtime,
            pub render: UnsafeCell<Frame>,
            pub identities: UnsafeCell<Vec<Identity>>,
        }
        impl Home {
            pub unsafe fn initialize(
                out: *mut Self,
                services: &'static abi::Resources,
                runtime: &'static abi::Runtime,
                _: impl FnOnce(),
                _: i32,
                _: bool,
            ) {
                out.write(Self {
                    slot: core::ptr::null(),
                    shown: bands::Slot::new(0),
                    released: false.into(),
                    services,
                    runtime,
                    render: Default::default(),
                    identities: Default::default(),
                })
            }
            pub fn release_masks(&self) {
                self.released.set(true)
            }
            pub fn prepare_scene(
                &self,
                frame: &mut Frame,
                identities: &[Identity],
                _: &mut bands::view::Widths,
                _: &mut Geometry,
                _: Option<()>,
            ) -> Option<(u16, bool)> {
                let count = usize::from(frame.paint.snapshot.books);
                assert!(identities.len() == count && frame.paint.covers.len() == count);
                assert!(identities.iter().zip(BOOKS).all(|(i, b)| i.path.bytes() == b));
                Some((count as u16, true))
            }
        }
        pub mod bands {
            use super::Home;
            use crate::app::scene::list::Use;
            use core::{
                ffi::c_void,
                ptr::{self, NonNull},
            };
            type Raw = *mut c_void;
            pub mod view {
                #[derive(Clone, Copy)]
                pub struct Widths;
            }
            use crate::app::scene::list::memo::{Memo, Receipt};
            pub struct Slot {
                pub memo: Memo,
            }
            impl Slot {
                pub fn new(commands: u16) -> Self {
                    Self { memo: Memo { receipt: Receipt { commands }, signature: 77, sample: Some(5) } }
                }
            }
            struct Published<'a> {
                receipt: &'a mut Receipt,
                source: *const c_void,
                signature: u32,
                popups: bool,
            }
            unsafe fn current(home: &Home) -> Option<NonNull<Slot>> {
                (crate::shown_source() == home.slot).then_some(NonNull::from(&home.shown))
            }
            unsafe fn replay(
                home: &Home, published: Published<'_>, sample: &mut Option<u8>, visit: Use, _: Raw, out: Raw,
            ) -> bool {
                assert!(published.signature == 77 && published.source.is_null() && !published.popups);
                assert!(*sample == Some(5) && visit.is_none() && !out.is_null() && home.released.get());
                crate::lend_home(u32::from(published.receipt.commands) + 60, out)
            }
            include!(concat!(env!("WORK"), "/home.rs"));
        }
    }
    pub mod epub {
        use core::ffi::c_void;
        type Raw = *mut c_void;
        pub mod render {
            pub mod actions {
                /// DetachedRows of the harness, whose destructor belongs to C++.
                #[repr(C)]
                pub struct DetachedRows(u32, *mut core::ffi::c_void, *const core::ffi::c_void);
                impl DetachedRows {
                    pub const EMPTY: Self = Self(0, core::ptr::null_mut(), core::ptr::null());
                }
            }
        }
        pub mod toolbar_bands {
            pub unsafe fn deliver(
                mut rows: super::render::actions::DetachedRows,
                visit: crate::app::scene::list::Use,
                context: super::Raw,
                out: super::Raw,
            ) -> bool {
                crate::deliver_rows((&raw mut rows).cast(), visit, context, out);
                true
            }
        }
        pub mod option_popup {
            pub unsafe fn current_source() -> *const core::ffi::c_void {
                crate::shown_source()
            }
            pub mod layer {
                /// The texts of a widget, here its first number.
                pub struct Copy(Box<u32>);
                impl Copy {
                    pub unsafe fn of(widget: *const core::ffi::c_void) -> Option<Self> {
                        crate::app::stable_owner::allocate(|p: *mut u32| p.write(widget.cast::<u32>().read())).map(Self)
                    }
                }
                impl crate::app::scene::list::layers::Saved for Copy {
                    fn raw(&self) -> *const core::ffi::c_void {
                        core::ptr::from_ref(&*self.0).cast()
                    }
                }
                impl Drop for Copy {
                    fn drop(&mut self) {
                        *self.0 = 0;
                    }
                }
            }
        }
        pub mod abi {
            use xp_ui::reader_chrome::{list::Theme, ListModel};
            #[repr(u8)]
            pub enum EndViewPhase {
                Keep,
            }
            pub struct XpEpubEndView {
                pub next: *mut ListModel,
                pub theme: *mut Theme,
                pub labels: [crate::app::abi::Text; 4],
                pub count: u16,
            }
            pub struct Drawing;
            impl Drawing {
                pub unsafe fn sample_theme(&self, _: &crate::app::abi::Resources, _: &mut Theme, _: u8) -> Result<(), ()> {
                    Ok(())
                }
            }
            pub struct XpEpubLeaves {
                pub end_view: unsafe fn(*mut core::ffi::c_void, EndViewPhase, *mut XpEpubEndView),
                pub child_drawing: Drawing,
            }
        }
        pub mod children {
            use core::ffi::c_void;
            pub mod list {
                pub type HeaderSample = [u8; 14];
            }
            #[path = "/list_navigation.rs"]
            pub mod list_navigation;
            pub mod commands {
                pub struct Commands(Vec<xp_ui::Command>, usize);
                impl Commands {
                    pub fn fixed(count: usize) -> Self {
                        Self(Vec::new(), count)
                    }
                    pub fn recover(&mut self, _: &crate::app::abi::Resources) -> bool {
                        let ok = self.0.try_reserve_exact(self.1).is_ok();
                        if ok {
                            self.0.resize(self.1, xp_ui::Command(0));
                        }
                        ok
                    }
                    pub fn as_mut_slice(&mut self) -> &mut [xp_ui::Command] {
                        &mut self.0
                    }
                }
            }
            pub mod owned {
                pub use crate::app::stable_owner::allocate;
                use xp_ui::reader_chrome::{list::Theme, ListModel};
                pub struct ListFrame {
                    pub commands: super::commands::Commands,
                    pub theme: Theme,
                    pub next: ListModel,
                    pub next_hits: (),
                }
                impl ListFrame {
                    pub unsafe fn initialize(out: *mut Self, _: u16) {
                        out.write(Self {
                            commands: super::commands::Commands::fixed(0),
                            theme: Theme(0),
                            next: ListModel(0),
                            next_hits: (),
                        })
                    }
                }
            }
            pub mod displayed {
                use super::list::HeaderSample;
                use crate::app::scene::list::{layered::Again, layers::{Native, Receipt}};
                const STATUS: HeaderSample = [9; 14];
                pub unsafe fn picture(slot: *const core::ffi::c_void) -> (Receipt, Option<HeaderSample>) {
                    (Receipt::of(*slot.cast::<Native>()), Some(STATUS))
                }
                pub struct Rebuild<'a> {
                    pub receipt: &'a Receipt,
                    pub status: Option<HeaderSample>,
                    pub again: Option<Again>,
                }
                impl Rebuild<'_> {
                    /// Record the list `number` again and compare it.
                    pub fn lend(&mut self, number: u32) -> bool {
                        assert_eq!(self.status, Some(STATUS));
                        self.again = unsafe { crate::lend_frame(number) }.then_some(Again(number));
                        self.again.is_some()
                    }
                }
            }
            pub mod menu_underlay {
                use super::displayed::Rebuild;
                pub struct MenuNavigation(pub crate::Operand);
                pub struct ChapterNavigation(pub crate::Operand);
                pub fn menu_rows(menu: &MenuNavigation, delivery: &mut Rebuild<'_>) -> bool {
                    delivery.lend(menu.0 .0)
                }
                impl ChapterNavigation {
                    pub fn rows(&self, delivery: &mut Rebuild<'_>) -> Option<bool> {
                        Some(delivery.lend(self.0 .0))
                    }
                }
                pub fn deliver_navigation(
                    frame: &super::owned::ListFrame,
                    count: u16,
                    rows: &mut super::end::EndRows<'_>,
                    _: &crate::app::abi::Resources,
                    _: xp_ui::reader_chrome::list::Screen,
                    delivery: &mut Rebuild<'_>,
                ) -> bool {
                    // Each row shows its name, so another name gives another picture.
                    let names = rows.frame.labels[..rows.frame.count as usize].iter();
                    let sum: usize = names.map(|l| l.0.iter().map(|&b| b as usize).sum::<usize>()).sum();
                    assert!(frame.next.0 == 5 && rows.owner == core::ptr::NonNull::dangling());
                    delivery.lend((usize::from(count) + sum % 90) as u32)
                }
            }
            pub mod end {
                use super::super::abi::{self as wire, EndViewPhase as Phase, XpEpubEndView};
                use crate::app::abi;
                use core::{
                    ffi::c_void,
                    mem::MaybeUninit,
                    ptr::{self, NonNull},
                };
                use xp_ui::reader_chrome::{list, ListModel as Model};
                const STR_EOB_HOME: u32 = 1;
                pub struct ThemeMode;
                impl ThemeMode {
                    #[allow(non_upper_case_globals)]
                    const List: u8 = 0;
                }
                pub struct EndRows<'a> {
                    pub services: &'static abi::Resources,
                    pub leaves: &'static wire::XpEpubLeaves,
                    pub owner: NonNull<c_void>,
                    pub frame: &'a XpEpubEndView,
                }
                pub struct ListRequest<'a> {
                    snapshot: &'a Model,
                    kind: list::Screen,
                    theme: &'a list::Theme,
                    count: u16,
                    window_capacity: u16,
                    generation: u32,
                }
                pub struct Prepared {
                    command_count: u16,
                }
                impl ListRequest<'_> {
                    fn prepare(
                        self,
                        commands: &mut [xp_ui::Command],
                        _: &mut EndRows<'_>,
                        next: &mut Model,
                        _: &mut (),
                    ) -> Result<Prepared, ()> {
                        assert!(commands.len() == 15 && self.window_capacity == 4 && self.generation == 1);
                        *next = *self.snapshot;
                        Ok(Prepared { command_count: self.count + 5 })
                    }
                }
                fn clear_canvas(_: &list::Theme) -> xp_ui::Command {
                    xp_ui::Command(1)
                }
                #[path = "/end_navigation.rs"]
                pub mod navigation;
                pub use navigation::EndNavigation;
            }
        }
    }

    // The activity side of the harness.
    use crate::Operand;
    use epub::children::{
        list_navigation::{finish_loading, handoff_files, handoff_library, install, Navigation},
        menu_underlay::{ChapterNavigation, MenuNavigation},
    };
    static SERVICES: abi::Resources = abi::Resources { recent_missing: |path| (unsafe { crate::moved() } && path == home::BOOKS[1]) as u8 };
    static LEAVES: epub::abi::XpEpubLeaves = epub::abi::XpEpubLeaves { end_view, child_drawing: epub::abi::Drawing };
    static mut SLOT: *const core::ffi::c_void = core::ptr::null();
    static mut NEXT: xp_ui::reader_chrome::ListModel = xp_ui::reader_chrome::ListModel(5);
    unsafe fn end_view(_: *mut core::ffi::c_void, _: epub::abi::EndViewPhase, out: *mut epub::abi::XpEpubEndView) {
        (*out).theme = SLOT.cast_mut().cast();
        (*out).next = &raw mut NEXT;
        for label in &mut (*out).labels {
            (&raw mut *label).write(abi::Text(b"/books/read.epub"));
        }
    }
    /// The activity closes with its list at `slot`. True if it still has the paths of its books.
    #[no_mangle]
    unsafe extern "C" fn close_screen(kind: u32, number: u32, slot: *const core::ffi::c_void, live: Option<&home::Home>) -> bool {
        SLOT = slot;
        match kind {
            0 => install(slot, Navigation::Menu(MenuNavigation(Operand(number)))),
            1 => install(slot, Navigation::Chapters(ChapterNavigation(Operand(number)))),
            2 => handoff_files(slot, files::presentation::Navigation { key: 1, operand: Operand(number), window: Some(1) }),
            3 => handoff_library(slot, library_list::session::Navigation(Operand(number))),
            4 => epub::children::end::navigation::handoff(core::ptr::NonNull::dangling(), &SERVICES, &LEAVES),
            _ => {
                let home = live.unwrap();
                home::bands::handoff(home, &home::bands::view::Widths);
                return (*home.identities.get()).iter().all(|i| !i.path.bytes().is_empty());
            }
        }
        true
    }
    #[no_mangle]
    unsafe extern "C" fn open_home(slot: *const core::ffi::c_void, books: u8, grid: bool) -> *mut home::Home {
        let frame = home::Frame {
            paint: home::Paint { snapshot: xp_ui::home::HomeState { books, grid }, covers: vec![] },
        };
        let paths = home::BOOKS.iter().take(books.into()).map(|b| home::Identity { path: resources::Text::copy(b) });
        Box::into_raw(Box::new(home::Home {
            slot,
            shown: home::bands::Slot::new(u16::from(books) + crate::extra()),
            released: false.into(),
            services: &SERVICES,
            runtime: &abi::Runtime,
            render: frame.into(),
            identities: paths.collect::<Vec<_>>().into(),
        }))
    }
    #[no_mangle]
    unsafe extern "C" fn close_home(home: *mut home::Home) {
        drop(Box::from_raw(home));
    }
    #[no_mangle]
    unsafe extern "C" fn end_loading() {
        finish_loading()
    }
}
extern "C" {
    fn moved() -> bool;
}
