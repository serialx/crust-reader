//! The shipping popup layer, app/scene/overlay.rs, with doubles for fonts, plans and the panel.
//!
//! check.py makes a library of it. The harnesses of the kept screens and of the popup sources use
//! that library in place of the firmware crate. The C++ side of each harness has the `layer_*`
//! functions, so one world decides what a label draws and which memory is refused.
// SAFETY(unsafe_code): this host fixture borrows the C++ layer's lock and panel for one synchronous call.
#![allow(warnings)]
extern crate alloc;
extern crate self as crust_platform;
pub fn render_owned() -> bool {
    unsafe { app::layer_held() != 0 }
}
use core::ffi::c_void;
type Raw = *mut c_void;

pub mod xp_core {
    pub mod glyph {
        include!(concat!(env!("WORK"), "/glyph.inc"));
    }
}
pub mod display_source {
    use core::ffi::c_void;
    include!(concat!(env!("WORK"), "/display_source.inc"));
}
pub mod font_registry {
    pub struct Owner;
}
pub mod ui_plan {
    /// XpUiPlan of Frame.h and of kept/Harness.h.
    #[repr(C)]
    pub struct Plan {
        pub clear: bool,
        pub drawn: u32,
    }
    extern "C" {
        pub fn xp_ui_plan_replay(plan: &Plan, band: &crate::xp_core::glyph::GlyphTarget) -> bool;
        pub fn xp_ui_plan_bytes(plan: &Plan) -> usize;
    }
}

mod app {
    use super::*;
    use crate::xp_core::glyph::GlyphTarget;
    use core::mem::MaybeUninit;
    use epub::display::Query;

    extern "C" {
        fn layer_target(out: *mut GlyphTarget);
        fn layer_turn(orientation: u8);
        fn layer_inverted() -> bool;
        fn layer_generation() -> u32;
        fn layer_release_fonts();
        fn layer_detach(source: Raw);
        fn layer_log(text: *const u8, len: usize);
        pub(super) fn layer_held() -> i32;
        fn layer_lock() -> Raw;
        fn layer_unlock(token: Raw);
        fn layer_renderer() -> Raw;
        fn layer_flash(text: *const u8) -> bool;
        fn layer_bounds(text: *const u8, out: *mut [i32; 4]);
        /// The kinds of ListBandPresentation::Popup.
        fn layer_draw(plan: *mut ui_plan::Plan, kind: u8, data: *const c_void, value: i16);
    }

    pub struct Resources {
        pub popup_facts: unsafe fn(&mut popup::Facts),
        pub font_owner: u32,
    }
    pub struct Epub {
        pub render_orientation: unsafe extern "C" fn(u8),
    }
    impl Epub {
        pub unsafe fn source(&self, source: Raw) {
            layer_detach(source)
        }
        pub unsafe fn font_release(&self, owner: u32) {
            assert_eq!(owner, 7);
            layer_release_fonts()
        }
        pub unsafe fn query(&self, query: Query) -> i32 {
            match query {
                Query::Inverted => layer_inverted().into(),
                Query::IsUc8279 => 0,
            }
        }
    }
    pub struct Runtime {
        pub render_try_lock: unsafe extern "C" fn() -> Raw,
        pub render_unlock: unsafe extern "C" fn(Raw),
    }
    pub struct App {
        pub resources: &'static Resources,
        pub epub: Epub,
        pub runtime: Runtime,
    }
    static APP: App = App {
        resources: &Resources {
            popup_facts: |_| (),
            font_owner: 7,
        },
        epub: Epub {
            render_orientation: layer_turn,
        },
        runtime: Runtime {
            render_try_lock: layer_lock,
            render_unlock: layer_unlock,
        },
    };
    pub fn app() -> Option<&'static App> {
        Some(&APP)
    }

    pub mod stable_owner {
        use alloc::{alloc::alloc, boxed::Box};
        use core::{alloc::Layout, ptr::NonNull};
        include!(concat!(env!("WORK"), "/allocate.inc"));
    }
    #[path = "/presentation_source.rs"]
    pub mod presentation_source;
    pub mod text_paint {
        pub struct Facts {
            pub flash: unsafe extern "C" fn(*const u8) -> bool,
        }
        pub static XP_APP_TEXT_FACTS: Facts = Facts {
            flash: super::layer_flash,
        };
    }
    pub mod popup {
        use super::*;
        #[derive(Default)]
        pub struct Facts;
        pub struct Bounds {
            pub x: i32,
            pub y: i32,
            pub w: i32,
            pub h: i32,
        }
        pub unsafe fn label_bounds(_: &Facts, text: &[u8]) -> Bounds {
            let mut b = [0; 4];
            layer_bounds(text.as_ptr(), &mut b);
            Bounds { x: b[0], y: b[1], w: b[2], h: b[3] }
        }
        pub unsafe fn label(_: &App, text: *const u8, value: i16, plan: &mut ui_plan::Plan) {
            layer_draw(plan, 1, text.cast(), value)
        }
        pub unsafe fn record_bar(_: &App, bar: [i32; 4], value: i16, plan: &mut ui_plan::Plan) {
            layer_draw(plan, 2, bar.as_ptr().cast(), value)
        }
    }
    pub mod epub {
        #[path = "/band_geometry.rs"]
        pub mod band_geometry;
        pub mod display {
            pub enum Query {
                Inverted,
                IsUc8279,
            }
            pub trait Physical {}
        }
        pub mod option_popup {
            pub mod layer {
                use crate::app::*;
                pub unsafe fn ui_font() -> i32 {
                    12
                }
                pub unsafe fn live(_: &Resources, plan: &mut ui_plan::Plan, widget: *const c_void, selection: i32) {
                    layer_draw(plan, 3, widget, selection as i16)
                }
                pub unsafe fn reader(_: &Resources, plan: &mut ui_plan::Plan, widget: *const c_void, selection: i32) {
                    layer_draw(plan, 4, widget, selection as i16)
                }
                pub unsafe fn saved(_: &Resources, plan: &mut ui_plan::Plan, copy: *const c_void, selection: i32, hints: bool) {
                    layer_draw(plan, if hints { 5 } else { 6 }, copy, selection as i16)
                }
            }
        }
    }
    pub mod scene {
        use super::*;
        pub mod list {
            use super::*;
            pub(in crate::app) use crate::app::presentation_source::{Operations, Replay, Rows, Use};
            pub struct Target {
                pub glyphs: GlyphTarget,
                pub native: Raw,
                pub fonts: *const font_registry::Owner,
            }
            pub unsafe fn target() -> Target {
                let mut glyphs = MaybeUninit::uninit();
                layer_target(glyphs.as_mut_ptr());
                Target {
                    glyphs: glyphs.assume_init(),
                    native: layer_renderer(),
                    fonts: core::ptr::null(),
                }
            }
            pub unsafe fn log_failure(message: &[u8]) {
                layer_log(message.as_ptr(), message.len())
            }
            extern "C" {
                pub fn xp_native_source_publish(source: *const c_void);
                pub fn xp_native_splash_adopt(out: Raw, frame: Raw, operations: *const Operations);
            }
            pub mod layers {
                pub const BUDGET: usize = 24 * 1024;
                pub const NO_BAR: i16 = i16::MIN;
                pub unsafe fn invert(bytes: *mut u8, count: usize) {
                    for byte in core::slice::from_raw_parts_mut(bytes, count) {
                        *byte = !*byte;
                    }
                }
            }
            pub mod record {
                use super::*;
                use alloc::boxed::Box;
                pub struct Below<'a> {
                    pub font: i32,
                    pub keep_list: bool,
                    pub header: Option<&'a core::ffi::CStr>,
                }
                pub unsafe fn generation(_: *const font_registry::Owner) -> u32 {
                    layer_generation()
                }
                /// The plan is the last allocation of a popup. An empty budget refuses it.
                pub unsafe fn popup(
                    _: &Target,
                    budget: usize,
                    below: &Below<'_>,
                    captured: &mut u32,
                    _: &mut bool,
                    _: impl FnMut(&[u8]),
                    draw: &mut dyn FnMut(&mut ui_plan::Plan),
                ) -> Result<Box<ui_plan::Plan>, ()> {
                    assert!(below.font == 12 && budget != 0);
                    let mut plan = crate::app::stable_owner::allocate(|p: *mut ui_plan::Plan| {
                        p.write(ui_plan::Plan { clear: false, drawn: 0 })
                    })
                    .ok_or(())?;
                    draw(&mut plan);
                    *captured = layer_generation();
                    Ok(plan)
                }
            }
        }
        #[path = "/kept.rs"]
        pub mod kept;
        #[path = "/overlay.rs"]
        pub mod overlay;

        #[no_mangle]
        unsafe extern "C" fn layer_clear() {
            overlay::clear_canvas()
        }
        /// The two entries of the Rust callers. The answer is 0 drawn, 1 unsupported or 2 refused.
        #[no_mangle]
        unsafe extern "C" fn layer_above(source: *const presentation_source::Source, request: &overlay::Request) -> u8 {
            overlay::above(source, request) as u8
        }
        #[no_mangle]
        unsafe extern "C" fn layer_visit(source: *const presentation_source::Source, visit: list::Use, context: Raw) {
            // app/scene/shown.rs: xp_screen_redraw asks in the same way.
            ((*source).replay)((*source).owner, visit, context, core::ptr::null_mut(), false);
        }
    }
}
