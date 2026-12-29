//! Doubles for the shipping option_popup/saved.rs and `Source` of option_popup.rs.
//! Saved.cpp has the shipping widget access, draws and compares.
#![allow(dead_code)]
mod xp_core {
    #[path = "utf8.rs"]
    pub mod utf8;
}
mod xp_ui {
    #[path = "scene.rs"]
    pub mod scene;
}
mod app {
    pub mod abi {
        use crate::xp_ui::scene::{Command, Rect};
        use std::ffi::{c_char, c_void, CString};
        extern "C" {
            fn p33_text(r: *const Rect, paint: i32, bold: bool, centered: bool, n: i32, s: *const c_char);
            fn p33_measure(s: *const c_char, bold: i32) -> i32;
        }
        pub const MEMORY_DEFAULT: u8 = 0;
        #[repr(C)]
        #[derive(Clone, Copy)]
        pub struct Text(*const u8, usize);
        impl Text {
            pub fn from_bytes(s: &[u8]) -> Self {
                Self(s.as_ptr(), s.len())
            }
            /// Prepared labels read the terminator.
            pub fn from_terminated(s: &[u8]) -> Self {
                assert_eq!(s.last(), Some(&0));
                Self(s.as_ptr(), s.len() - 1)
            }
            pub unsafe fn bytes(&self) -> Option<&[u8]> {
                Some(std::slice::from_raw_parts(self.0, self.1))
            }
        }
        #[derive(Default)]
        pub struct Metrics {
            pub body_font: i32,
            pub popup_padding: i16,
            pub popup_gap: i16,
            pub popup_side_margin: i16,
            pub selection_padding: i16,
            pub popup_radius: u8,
            pub popup_border: u8,
            pub selection: u8,
            pub row_radius: u8,
        }
        pub struct Facts {
            pub metrics: Metrics,
            pub width: i16,
            pub height: i16,
        }
        pub struct Resources {
            pub theme_snapshot: unsafe extern "C" fn(*mut c_void, *mut Facts),
            pub buffer_allocate: unsafe extern "C" fn(u8, usize) -> *mut u8,
            pub buffer_release: unsafe extern "C" fn(u8, *mut u8),
        }
        impl Resources {
            pub unsafe fn line_height(&self, font: i32) -> i32 {
                assert_eq!(font, 1);
                16
            }
            pub unsafe fn text_width(&self, text: Text, font: i32, style: u8) -> i32 {
                assert_eq!(font, 1);
                let text = CString::new(text.bytes().unwrap()).unwrap();
                p33_measure(text.as_ptr().cast(), style.into())
            }
            pub unsafe fn draw_text(&self, cmd: &Command, _: Rect, text: Text) {
                assert_eq!(*text.0.add(text.1), 0);
                let (bold, centered) = (cmd.style == 1, cmd.align == 1);
                p33_text(&cmd.rect, cmd.paint.into(), bold, centered, cmd.max_lines.into(), text.0.cast());
            }
        }
    }
    #[path = "text_fit.rs"]
    pub mod text_fit;
    pub mod option_popup {
        use super::abi::{Resources, Text};
        use crate::xp_ui::scene::Rect;
        use std::{ffi::c_void, mem::MaybeUninit};
        extern "C" {
            fn p33_shape(r: *const Rect, paint: i32, radius: i32, width: i32);
            static XP_EPUB_OPTIONS: Options;
            fn xp_reader_popup_index(popup: *const c_void) -> i32;
        }
        unsafe fn shape(rect: Rect, paint: u8, radius: u8, width: u8) {
            p33_shape(&rect, paint.into(), radius.into(), width.into());
        }
        /// The part of the native table that the painter and the copy use, in the order of Saved.cpp.
        #[repr(C)]
        pub struct Options {
            begin: unsafe extern "C" fn(*const Source, i16, *mut Text, *mut Rect) -> i32,
            window: unsafe extern "C" fn(*const Source, Rect, i32, *mut i32) -> i32,
            row: unsafe extern "C" fn(*const Source, Rect, i32, bool, *mut u8) -> Text,
            rows: Rows,
        }
        #[repr(C)]
        struct Rows {
            label: unsafe extern "C" fn(*const c_void, u32) -> *const u8,
            white: White,
        }
        #[repr(C)]
        struct White {
            window: unsafe extern "C" fn(*const c_void, *mut i32) -> i32,
        }
        include!("app/option_popup/source.rs");
        #[path = "saved.rs"]
        mod saved;

        #[repr(C)]
        struct Case {
            safe: Rect,
            radius: i32,
            invert_fill: i32,
            border: i32,
        }
        thread_local!(static CASE: std::cell::Cell<*const Case> = const { std::cell::Cell::new(std::ptr::null()) });
        // The numbers of UITheme in Saved.cpp.
        unsafe extern "C" fn theme(_: *mut std::ffi::c_void, out: *mut super::abi::Facts) {
            let case = &*CASE.get();
            out.write(super::abi::Facts {
                metrics: super::abi::Metrics {
                    body_font: 1,
                    popup_padding: 11,
                    popup_gap: 5,
                    popup_side_margin: 9,
                    selection_padding: 6,
                    popup_radius: 10,
                    popup_border: case.border as u8,
                    selection: u8::from(case.invert_fill == 0),
                    row_radius: case.radius as u8,
                },
                width: 480,
                height: 800,
            });
        }
        extern "C" {
            fn p33_allocate(domain: u8, bytes: usize) -> *mut u8;
            fn p33_release(domain: u8, block: *mut u8);
        }
        pub static RESOURCES: Resources = Resources {
            theme_snapshot: theme,
            buffer_allocate: p33_allocate,
            buffer_release: p33_release,
        };
        /// One of `live` and `copy` is null, as in layer.rs.
        #[no_mangle]
        unsafe extern "C" fn p33_paint(live: *mut c_void, copy: *const c_void, n: i32, case: *const Case) -> bool {
            CASE.set(case);
            let source = Source {
                live,
                saved: copy,
                selection: n as i16,
                title: true,
            };
            let (mut title, mut safe) = (MaybeUninit::uninit(), Rect::default());
            let count = source.begin(&XP_EPUB_OPTIONS, 16, &mut title, &mut safe);
            saved::paint(&RESOURCES, &source, safe, count)
        }
        #[no_mangle]
        unsafe extern "C" fn p33_free(copy: *mut c_void) {
            saved::release(copy.cast());
        }
        #[no_mangle]
        unsafe extern "C" fn p33_title(copy: *const c_void, caption: bool, out: *mut Text) {
            out.write((*copy.cast::<saved::Dialog>()).title(caption));
        }
    }
    pub struct App {
        pub resources: &'static abi::Resources,
    }
    static APP: App = App {
        resources: &option_popup::RESOURCES,
    };
    pub fn app() -> Option<&'static App> {
        Some(&APP)
    }
}
