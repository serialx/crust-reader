//! The stored callback with small label owners. Each owner lends a table that the
//! fixture can change after publication, as a live child can.
#![allow(dead_code, unused_imports, private_interfaces)]
extern crate self as xp_ui;
mod app {
    pub mod abi {
        pub struct Resources(pub u8);
    }
    pub mod epub {
        pub struct EpubSession(pub u8);
    }
    pub mod scene {
        use core::ffi::c_void;
        use xp_ui::ffi::SceneView;
        pub mod list {
            use core::ffi::c_void;
            pub type Use = Option<unsafe extern "C" fn(*mut c_void, *mut c_void)>;
            pub type Replay =
                unsafe extern "C" fn(*mut c_void, Use, *mut c_void, *mut c_void, bool) -> bool;
        }
        #[repr(transparent)]
        pub struct SimpleScreen(u8);
        #[allow(non_upper_case_globals)]
        impl SimpleScreen {
            pub const ReaderList: Self = Self(crate::READER_LIST);
        }
        extern "C" {
            pub fn xp_native_simple_band_prepare(
                screen: SimpleScreen,
                value: *const u8,
                length: usize,
                view: *const SceneView,
                paint: *const c_void,
                operands: *mut c_void,
            ) -> *mut c_void;
        }
    }
    pub mod startup {
        pub mod replay {
            // Native writes the receipt. The host pointers are 64 bits.
            pub type Receipt = [u64; 9];
        }
    }
    pub mod list {
        pub trait Rows {
            fn replay_labels(&self) -> super::menu_underlay::RowLabels;
        }
    }
    pub mod menu_underlay {
        use super::{
            abi, bookmark_window, chapters, clipping_window,
            epub::EpubSession,
            owned::{Menu, Percent},
            scene::{
                self,
                list::{Replay, Use},
            },
            startup::replay::Receipt,
        };
        use core::{
            ffi::c_void,
            ptr::{self, NonNull},
        };
        use xp_ui::{
            ffi::SceneView,
            reader_chrome::list::{self, Screen},
            scene::{Command, Refresh},
        };
        include!("app/record.rs");
        extern "C" {
            fn underlay(owner: *const c_void, count: u16, delivery: Raw)
                -> Option<NonNull<c_void>>;
        }
        // A native stand-in rebuilds the page and the menu.
        unsafe fn replay_percent(
            owner: &Percent,
            parent: &EpubSession,
            count: u16,
            delivery: *mut Delivery,
        ) -> bool {
            assert_eq!(parent.0, 7);
            underlay(ptr::from_ref(owner).cast(), count, delivery.cast()).is_some()
        }
    }
    type Table = [*const u8; 8];
    fn at(table: &Table, handle: u32) -> *const u8 {
        table
            .get(handle as usize & 0xff)
            .copied()
            .unwrap_or(core::ptr::null())
    }
    pub mod bookmark_window {
        pub struct Window(pub super::Table);
    }
    pub mod chapters {
        pub struct Window(pub super::Table);
    }
    pub mod clipping_window {
        pub struct Window(pub super::Table);
    }
    pub mod owned {
        pub struct Menu(pub super::Table);
        pub struct Percent(pub super::Table);
    }
    pub mod menu_view {
        pub fn replay_label(
            m: &super::owned::Menu,
            s: &super::abi::Resources,
            h: u32,
        ) -> *const u8 {
            assert_eq!(s.0, 7);
            super::at(&m.0, h)
        }
    }
    pub mod chapter_view {
        pub fn replay_label(
            w: &super::chapters::Window,
            s: &super::abi::Resources,
            present: bool,
            h: u32,
        ) -> *const u8 {
            assert!(s.0 == 7 && present);
            super::at(&w.0, h)
        }
    }
    pub mod bookmark_view {
        pub fn replay_label(
            w: &super::bookmark_window::Window,
            p: &super::epub::EpubSession,
            h: u32,
        ) -> *const u8 {
            assert_eq!(p.0, 7);
            super::at(&w.0, h)
        }
    }
    pub mod clipping_view {
        pub fn replay_label(
            w: &super::clipping_window::Window,
            s: &super::abi::Resources,
            h: u32,
        ) -> *const u8 {
            assert_eq!(s.0, 7);
            super::at(&w.0, h)
        }
    }
    pub mod end {
        use core::{ffi::c_void, ptr::NonNull};
        pub unsafe fn replay_label(
            owner: NonNull<c_void>,
            s: &super::abi::Resources,
            h: u32,
        ) -> *const u8 {
            assert_eq!(s.0, 7);
            super::at(owner.cast().as_ref(), h)
        }
    }
    use core::{ffi::c_void, ptr::NonNull};
    use menu_underlay::{Record, RowLabels, Rows};
    use xp_ui::{reader_chrome::list::Screen, scene::Command};
    #[no_mangle]
    unsafe extern "C" fn stored() -> scene::list::Replay {
        menu_underlay::REPLAY.unwrap()
    }
    #[no_mangle]
    unsafe extern "C" fn complete(
        slot: *mut c_void,
        kind: Screen,
        percent: bool,
        empty: bool,
        count: u16,
        commands: *const Command,
        owner: *mut c_void,
        services: *const c_void,
    ) {
        let labels = match kind {
            Screen::Menu => RowLabels::Menu(owner.cast(), services.cast()),
            Screen::Chapters => RowLabels::Chapters(owner.cast(), services.cast(), true),
            Screen::Bookmarks => RowLabels::Bookmarks(owner.cast(), services.cast()),
            Screen::Clippings => RowLabels::Clippings(owner.cast(), services.cast()),
            _ => RowLabels::End(NonNull::new(owner).unwrap(), services.cast()),
        };
        if percent {
            Record::complete(
                slot,
                kind,
                empty,
                count,
                Rows::Percent(owner.cast(), services.cast()),
            );
            return;
        }
        struct Painted(RowLabels);
        impl list::Rows for Painted {
            fn replay_labels(&self) -> RowLabels {
                self.0
            }
        }
        let view = xp_ui::ffi::SceneView {
            commands,
            text: core::ptr::null(),
            interactions: core::ptr::null(),
            generation: 1,
            command_count: count,
            text_len: 0,
            interaction_count: 0,
            refresh: 0,
            reserved: 0,
        };
        menu_underlay::retain(slot, kind, empty, &view, &Painted(labels));
    }
}
pub mod scene {
    use core::ffi::c_void;
    pub type Command = c_void;
    #[repr(u8)]
    pub enum Refresh {
        None,
    }
    pub type Interaction = c_void;
}
pub mod ffi {
    use super::scene::*;
    #[repr(C)]
    pub struct SceneView {
        pub commands: *const Command,
        pub text: *const u8,
        pub interactions: *const Interaction,
        pub generation: u32,
        pub command_count: u16,
        pub text_len: u16,
        pub interaction_count: u16,
        pub refresh: u8,
        pub reserved: u8,
    }
}
pub mod reader_chrome {
    pub mod list {
        include!("screen.rs");
    }
}
include!("ids.rs");
