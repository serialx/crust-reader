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

    pub struct Text {
        pub data: *const u8,
    }
    pub struct Resources;
    impl Resources {
        pub unsafe fn translate(&self, id: u16) -> Text {
            assert_eq!(id, xp_core::i18n::ids::STR_DELETE_ITEM_CONFIRM);
            Text {
                data: p32_heading(),
            }
        }
    }
    pub struct Epub {
        pub render_orientation: unsafe extern "C" fn(u8),
    }
    pub struct App {
        pub resources: &'static Resources,
        pub epub: Epub,
    }
    extern "C" {
        fn p32_heading() -> *const u8;
        fn p32_turn(orientation: u8);
        fn p32_deliver(slot: Raw, digest: u32, commands: u16, visit: scene::list::Use, context: Raw, out: Raw) -> bool;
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
            }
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

        #[derive(PartialEq)]
        pub(in crate::app) enum SimpleScreen {
            Wifi,
        }
        /// The native painter of the Wi-Fi list. It reads the texts behind the receipt and asks
        /// the owner of the receipt for the names.
        pub(in crate::app) unsafe fn xp_native_simple_band_prepare(
            screen: SimpleScreen,
            _: *const c_void,
            _: usize,
            view: *const xp_ui::ffi::SceneView,
            _: *const c_void,
            binding: Raw,
        ) {
            assert!(screen == SimpleScreen::Wifi);
            let binding = &*binding.cast::<startup::replay::Binding>();
            assert!(ptr::fn_addr_eq(binding.replay, wifi::replay::xp_wifi_replay as list::Replay));
            let commands = core::slice::from_raw_parts((*view).commands, (*view).command_count.into());
            let owner = &**binding.slot.cast::<*const wifi::Wifi>();
            let text = &*binding.slot.byte_add(p32_receipt()).cast::<wifi::wifi_owner::PresentedText>();
            let rows = &mut *binding.delivery;
            assert!(!rows.repeat);
            rows.delivered = p32_deliver(
                binding.slot,
                owner.picture(commands, text),
                commands.len() as u16,
                rows.visit,
                rows.context,
                rows.out,
            );
        }
        extern "C" {
            pub(in crate::app) fn p32_receipt() -> usize;
        }
    }

    pub mod startup {
        pub mod replay {
            use super::super::*;
            pub(in crate::app) struct Binding {
                pub slot: Raw,
                pub replay: scene::list::Replay,
                pub delivery: *mut Delivery,
            }
            pub(in crate::app) struct Delivery {
                pub visit: scene::list::Use,
                pub context: Raw,
                pub out: Raw,
                pub repeat: bool,
                pub delivered: bool,
            }
            extern "C" {
                pub(in crate::app) fn xp_native_simple_current(slot: Raw) -> bool;
            }
            pub(in crate::app) mod menu {
                use super::*;
                pub(in crate::app) unsafe fn freeze_network(slot: Raw, network: Raw, commands: &[Command], out: Raw) -> bool {
                    assert!(!network.is_null());
                    p32_deliver(slot, digest(commands, 0), commands.len() as u16, None, ptr::null_mut(), out)
                }
            }
            pub(in crate::app) mod dialog {
                use super::*;
                pub(in crate::app) type Use = scene::list::Use;
                pub(in crate::app) type Raw = *mut c_void;
                extern "C" {
                    fn p32_question(heading: *const u8, body: *const u8, selection: u8) -> u32;
                }
                /// p25 runs the shipping one.
                pub(in crate::app) unsafe fn xp_native_dialog_begin(
                    layout: Raw, heading: *const u8, body: *const u8, selection: u8, out: Raw,
                ) -> *const c_void {
                    if p32_deliver(layout, p32_question(heading, body, selection), 9, None, ptr::null_mut(), out) {
                        out
                    } else {
                        ptr::null()
                    }
                }
                #[path = "/question.rs"]
                pub(in crate::app) mod kept;
                #[no_mangle]
                unsafe extern "C" fn p32_leave_question(slot: Raw, body: *const u8, selection: u8) {
                    kept::keep(slot, body, selection)
                }
            }
        }
    }

    pub mod wifi {
        use super::*;
        use core::cell::{Cell, UnsafeCell};
        use core::marker::PhantomData;
        use xp_ui::ffi::SceneView;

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
            extern "C" {
                pub(in crate::app) fn xp_native_wifi_loan(owner: Raw, expected: scene::list::Replay, slot: *mut Raw) -> u16;
                pub(in crate::app) fn xp_wifi_replay(_: Raw, _: scene::list::Use, _: Raw, _: Raw, _: bool) -> bool;
            }
        }
        #[path = "/wifi.rs"]
        mod kept;

        /// The receipt and its texts, the rows of the visit, and their names.
        pub(in crate::app) struct Wifi {
            storage: UnsafeCell<[u64; 12]>,
            rows: Cell<Vec<u32>>,
            names: Cell<u32>,
        }
        impl Wifi {
            pub fn presentation_storage(&self) -> Raw {
                self.storage.get().cast()
            }
            pub fn picture(&self, commands: &[Command], text: &PresentedText) -> u32 {
                assert_ne!(self.names.get(), 0);
                digest(commands, self.names.get() * 5 + text.ip)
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
                        storage: UnsafeCell::new([0; 12]),
                        rows: Cell::new(Vec::new()),
                        names: Cell::new(0),
                    })
                })
            }
        }
        #[no_mangle]
        unsafe extern "C" fn p32_open_wifi(seed: u32, slot: *mut Raw, commands: *mut u16) -> *mut Wifi {
            let wifi = new_picker(Child::Settings).unwrap();
            let rows: Vec<u32> = (0..5).map(|i| seed + i * i).collect();
            *slot = wifi.presentation_storage();
            *commands = 5;
            wifi.names.set(seed + 1);
            wifi.rows.set(rows);
            slot.read().byte_add(scene::p32_receipt()).cast::<PresentedText>().write(PresentedText { ip: seed });
            Box::into_raw(wifi)
        }
        #[no_mangle]
        unsafe extern "C" fn p32_wifi_picture(wifi: &Wifi) -> u32 {
            let rows = wifi.rows.take();
            let commands: Vec<_> = rows.iter().map(|&resource| Command { resource }).collect();
            wifi.rows.set(rows);
            let text = &*wifi.presentation_storage().byte_add(scene::p32_receipt()).cast();
            wifi.picture(&commands, text)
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

    pub mod network_modes {
        use super::*;
        use xp_ui::{model::ListState, network::modes};
        pub(in crate::app) struct ModeRows {
            count: u16,
        }
        pub(in crate::app) struct Labels<'a> {
            rows: &'a ModeRows,
            app: &'a Resources,
        }
        extern "C" {
            fn p32_title() -> u32;
            fn xp_mode_rows_create() -> Raw;
            fn xp_mode_rows_destroy(rows: Raw);
        }
        impl modes::Resources for Labels<'_> {
            fn title(&self) -> u32 {
                let _ = self.app;
                unsafe { u32::from(self.rows.count) + p32_title() }
            }
        }
        pub(in crate::app) struct Physical {
            layout: unsafe fn(Raw, *mut modes::Layout),
            rows: unsafe fn(Raw) -> ModeRows,
        }
        static XP_NETWORK_MODES_PHYSICAL: Physical = Physical {
            layout: |_, out| unsafe { out.write(modes::Layout(40)) },
            rows: |_| ModeRows { count: 4 },
        };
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
        unsafe extern "C" fn p32_menu_picture(selected: i32) -> u32 {
            let mut commands = [Command::default(); 24];
            let labels = &mut Labels {
                rows: &ModeRows { count: 4 },
                app: &Resources,
            };
            let (_, used) = modes::build(&mut commands, &mut Default::default(), state(selected, false),
                modes::Layout(40), labels, 4).unwrap();
            digest(&commands[..used], 0)
        }
        #[no_mangle]
        unsafe extern "C" fn p32_leave_menu(commands: *const Command, recorded: u8, selected: i32) {
            // The activity can have accepted a movement that never reached the panel.
            kept::keep(commands, recorded, state(selected, true))
        }
    }
}
