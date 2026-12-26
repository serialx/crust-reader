//! The shipping kept modules with small activities. An activity shows one frame, leaves and is
//! then overwritten and freed, so a kept screen that still reads it fails.
extern crate layer as _;
use core::ffi::c_void;
use std::{
    alloc::{GlobalAlloc, Layout, System},
    ptr,
    sync::atomic::{AtomicIsize, Ordering},
};
use xp_ui::scene::Command;

type Raw = *mut c_void;

extern "C" {
    fn permit() -> bool;
}
/// Each request counts towards the refusal, as the nothrow requests of C++ do.
struct Counted;
static BLOCKS: AtomicIsize = AtomicIsize::new(0);
unsafe impl GlobalAlloc for Counted {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        if !permit() {
            return ptr::null_mut();
        }
        BLOCKS.fetch_add(1, Ordering::Relaxed);
        System.alloc(layout)
    }
    unsafe fn dealloc(&self, p: *mut u8, layout: Layout) {
        BLOCKS.fetch_sub(1, Ordering::Relaxed);
        System.dealloc(p, layout)
    }
}
#[global_allocator]
static HEAP: Counted = Counted;
#[no_mangle]
extern "C" fn p32_blocks() -> isize {
    BLOCKS.load(Ordering::Relaxed)
}

fn digest(commands: &[Command], extra: u32) -> u32 {
    commands
        .iter()
        .fold(extra, |sum, c| sum.wrapping_mul(31).wrapping_add(c.resource + 1))
}

mod app {
    use super::*;

    pub struct Resources;
    #[derive(Clone, Copy)]
    pub struct Epub {
        pub render_orientation: unsafe extern "C" fn(u8),
    }
    pub struct App {
        pub resources: &'static Resources,
        pub epub: Epub,
    }
    extern "C" {
        fn p32_turn(orientation: u8);
        fn p32_title() -> u32;
        fn p32_record(digest: u32, expected: u32, out: Raw) -> bool;
    }
    use scene::list::memo::Memo;
    /// The picture of a Rust list. A text of the translation and the popups belong to it.
    fn picture(memo: &Memo, commands: &[Command], extra: u32) -> u32 {
        let sum = digest(commands, extra + unsafe { p32_title() });
        sum.wrapping_mul(31).wrapping_add(memo.receipt.popup.into())
    }
    unsafe fn show(memo: &mut Memo, commands: &[Command], extra: u32, popup: u8) -> u32 {
        memo.receipt.commands = commands.len() as u16;
        memo.receipt.popup = popup;
        memo.receipt.digest = picture(memo, commands, extra);
        memo.receipt.digest
    }
    /// A changed picture is refused after its rows were recorded.
    unsafe fn record(memo: &Memo, commands: &[Command], extra: u32, out: Raw) -> Result<(), ()> {
        assert_eq!(commands.len(), memo.receipt.commands.into());
        p32_record(picture(memo, commands, extra), memo.receipt.digest, out).then_some(()).ok_or(())
    }
    /// What a screen of this check stores behind its commands or in its visit.
    #[repr(C)]
    pub(in crate::app) struct Shown {
        source: [Raw; 2],
        memo: Memo,
    }
    static APP: App = App {
        resources: &Resources,
        epub: Epub {
            render_orientation: p32_turn,
        },
    };
    pub fn app() -> Option<&'static App> {
        Some(&APP)
    }

    pub mod stable_owner {
        use std::{alloc::{alloc, Layout}, boxed::Box, ptr::NonNull};
        include!("allocate.rs");
    }
    #[allow(dead_code)]
    #[path = "/geometry.rs"]
    mod geometry;
    pub mod epub {
        pub mod book_owner {
            pub mod log {
                pub unsafe fn with_tail(_: crate::app::Epub, _: u8, _: &[u8; 3], _: core::fmt::Arguments<'_>, _: &[u8]) {
                    unreachable!("An update never runs here")
                }
            }
        }
        pub mod children {
            pub mod list {
                #[derive(Clone, Copy)]
                pub struct HeaderSample;
            }
        }
        pub mod band_geometry {
            pub(in crate::app) use crate::app::geometry::BandGeometry;
        }
    }
    #[allow(dead_code)]
    #[path = "/source.rs"]
    mod presentation_source;

    pub mod scene {
        use super::*;
        pub mod list {
            use super::*;
            pub(in crate::app) use crate::app::presentation_source::{Operations, Replay, Rows, Use};
            pub(in crate::app) struct Glyphs {
                pub orientation: u8,
            }
            pub(in crate::app) struct Target {
                pub glyphs: Glyphs,
            }
            extern "C" {
                fn p32_angle() -> u8;
                pub(in crate::app) fn xp_native_splash_adopt(out: Raw, frame: Raw, operations: *const Operations);
                fn xp_native_source_publish(source: *const c_void);
            }
            /// The receipt of a list that Rust recorded. p33 runs the shipping one.
            pub(in crate::app) mod layers {
                #[derive(Clone, Copy, Default)]
                pub(in crate::app) struct Receipt {
                    pub digest: u32,
                    pub commands: u16,
                    pub popup: u8,
                }
                impl Receipt {
                    pub fn has_options(&self) -> bool {
                        self.popup > 1
                    }
                }
            }
            mod layered {
                /// An update never runs here.
                pub(in crate::app) enum Installed {}
                #[allow(dead_code)] // No picture is lent from a memo here.
                pub(in crate::app) struct Published<'a> {
                    pub receipt: &'a mut super::layers::Receipt,
                    pub source: *const crate::c_void,
                    pub signature: u32,
                    pub popups: bool,
                }
                pub(in crate::app) struct Shown {
                    pub receipt: super::layers::Receipt,
                    pub signature: u32,
                    pub complete: bool,
                    pub bands: usize,
                }
                impl Installed {
                    pub fn finish(self) -> Shown {
                        match self {}
                    }
                }
            }
            // Its size check is for the C3.
            #[allow(dead_code, unused_imports)]
            #[path = "/memo.rs"]
            pub(in crate::app) mod memo;
            pub(in crate::app) unsafe fn target() -> Target {
                Target {
                    glyphs: Glyphs {
                        orientation: p32_angle(),
                    },
                }
            }
        }
        #[allow(dead_code)]
        #[path = "/kept.rs"]
        pub(in crate::app) mod kept;
        // Its size checks are for the C3.
        #[allow(unused_imports)]
        #[path = "/kept_list.rs"]
        pub(in crate::app) mod kept_list;
    }

    pub mod startup {
        pub mod replay {
            use super::super::*;
            extern "C" {
                pub(in crate::app) fn xp_native_simple_current(slot: Raw) -> bool;
            }
            pub(in crate::app) mod menu {
                use super::*;
                pub(in crate::app) unsafe fn memo<'a>(slot: Raw) -> &'a Memo {
                    &(*slot.cast::<Shown>()).memo
                }
                pub(in crate::app) unsafe fn freeze_network(
                    _: &App,
                    memo: &Memo,
                    network: crate::app::network_modes::ModeRows,
                    commands: &[Command],
                    out: Raw,
                ) -> Result<(), ()> {
                    assert_eq!(network.count, 4);
                    record(memo, commands, 0, out)
                }
            }
        }
    }

    pub mod wifi {
        use super::*;
        use core::cell::{Cell, UnsafeCell};
        use core::marker::PhantomData;

        pub(in crate::app) struct Global;
        pub(in crate::app) enum Child {
            Settings,
        }
        pub(in crate::app) mod wifi_owner {
            use super::*;
            #[repr(C)]
            #[derive(Clone, Copy, Default)]
            pub(in crate::app) struct PresentedText {
                pub ip: u32,
            }
            pub(in crate::app) struct SavedView<M> {
                pub rows: Vec<u32>,
                pub names: u32,
                pub memory: PhantomData<M>,
            }
        }
        use wifi_owner::{PresentedText, SavedView};
        pub(in crate::app) mod replay {
            use super::*;
            pub(in crate::app) fn slot(wifi: &Wifi) -> *mut Shown {
                wifi.storage.get()
            }
            pub(in crate::app) unsafe fn freeze(
                wifi: &Wifi, text: &PresentedText, memo: &Memo, commands: &[Command], out: Raw,
            ) -> Result<(), ()> {
                record(memo, commands, wifi.extra(text), out)
            }
        }
        #[path = "/wifi.rs"]
        mod kept;

        /// The receipt and its texts, the rows of the visit, and their names.
        pub(in crate::app) struct Wifi {
            storage: UnsafeCell<Shown>,
            text: Cell<PresentedText>,
            rows: Cell<Vec<u32>>,
            names: Cell<u32>,
        }
        impl Wifi {
            fn extra(&self, text: &PresentedText) -> u32 {
                assert_ne!(self.names.get(), 0);
                self.names.get() * 5 + text.ip
            }
            pub fn kept_text(&self) -> PresentedText {
                self.text.get()
            }
            pub fn take_saved_view(&self, used: usize) -> Option<Box<SavedView<Global>>> {
                unsafe {
                    stable_owner::allocate(|p: *mut SavedView<Global>| {
                        let rows = self.rows.take();
                        assert_eq!(rows.len(), used);
                        p.write(SavedView {
                            rows,
                            names: self.names.get(),
                            memory: PhantomData,
                        })
                    })
                }
            }
            pub fn rebuild_saved_view(&self, view: &SavedView<Global>, _: &PresentedText, commands: &mut [Command]) -> Option<usize> {
                assert_eq!(commands.len(), view.rows.len());
                for (command, row) in commands.iter_mut().zip(&view.rows) {
                    command.resource = *row;
                }
                self.names.set(view.names);
                Some(commands.len())
            }
        }
        fn new_picker(_: Child) -> Option<Box<Wifi>> {
            unsafe {
                stable_owner::allocate(|p: *mut Wifi| {
                    p.write(Wifi {
                        storage: UnsafeCell::new(Shown {
                            source: [ptr::null_mut(); 2],
                            memo: Memo::default(),
                        }),
                        text: Cell::default(),
                        rows: Cell::new(Vec::new()),
                        names: Cell::new(0),
                    })
                })
            }
        }
        #[no_mangle]
        unsafe extern "C" fn p32_open_wifi(seed: u32, popup: u8, slot: *mut Raw, digest: *mut u32) -> *mut Wifi {
            let wifi = new_picker(Child::Settings).unwrap();
            let rows: Vec<u32> = (0..5).map(|i| seed + i * i).collect();
            let commands: Vec<_> = rows.iter().map(|&resource| Command { resource }).collect();
            wifi.names.set(seed + 1);
            wifi.rows.set(rows);
            wifi.text.set(PresentedText { ip: seed });
            let shown = &mut *wifi.storage.get();
            *digest = show(&mut shown.memo, &commands, wifi.extra(&wifi.kept_text()), popup);
            *slot = wifi.storage.get().cast();
            Box::into_raw(wifi)
        }
        #[no_mangle]
        unsafe extern "C" fn p32_leave_wifi(wifi: &Wifi) {
            kept::keep(wifi)
        }
        #[no_mangle]
        unsafe extern "C" fn p32_close_wifi(wifi: *mut Wifi) {
            ptr::drop_in_place(wifi);
            wifi.write_bytes(0xdd, 1);
            std::alloc::dealloc(wifi.cast(), Layout::new::<Wifi>());
        }
    }

    pub mod settings {
        pub fn sample_layout(out: &mut xp_ui::network::modes::Layout) {
            out.0 = 40;
        }
    }
    pub mod network_modes {
        use super::*;
        use xp_ui::{model::ListState, network::modes};
        #[derive(Clone, Copy)]
        pub(in crate::app) struct ModeRows {
            pub(super) count: u16,
        }
        pub(in crate::app) struct Labels<'a> {
            rows: &'a ModeRows,
            app: &'a Resources,
        }
        impl ModeRows {
            fn snapshot(_: &App) -> Option<Box<Self>> {
                // SAFETY: the initializer writes the only field before returning.
                unsafe { stable_owner::allocate(|p: *mut Self| p.write(Self { count: 4 })) }
            }
        }
        impl modes::Resources for Labels<'_> {
            fn title(&self) -> u32 {
                let _ = self.app;
                unsafe { u32::from(self.rows.count) + p32_title() }
            }
        }
        #[path = "/modes.rs"]
        mod kept;

        fn state(selected: i32, moving: bool) -> ListState {
            ListState {
                selected,
                top: 1,
                pending_scroll: moving.into(),
                follow: moving.into(),
            }
        }
        #[no_mangle]
        unsafe extern "C" fn p32_show_menu(slot: *mut Shown, selected: i32, popup: u8) -> u32 {
            let mut commands = [Command::default(); 24];
            let labels = &mut Labels {
                rows: &ModeRows { count: 4 },
                app: &Resources,
            };
            let (_, used) = modes::build(&mut commands, &mut Default::default(), state(selected, false),
                modes::Layout(40), labels, 4).unwrap();
            slot.write(Shown {
                source: [ptr::null_mut(); 2],
                memo: Memo::default(),
            });
            show(&mut (*slot).memo, &commands[..used], 0, popup)
        }
        #[no_mangle]
        extern "C" fn p32_menu_slot() -> usize {
            size_of::<Shown>()
        }
        #[no_mangle]
        unsafe extern "C" fn p32_leave_menu(commands: *const Command, recorded: u8, selected: i32) {
            // The activity can have accepted a movement that never reached the panel.
            kept::keep(commands, recorded, state(selected, true))
        }
    }
}
