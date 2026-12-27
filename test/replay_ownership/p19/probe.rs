//! The label adapter, its page strip and the label painter are the shipping text. Fonts, heap and panel are doubles.
#![allow(dead_code, unused_imports, clippy::all)]
use std::alloc::{GlobalAlloc, Layout, System};

const PLAN: usize = 64;
extern "C" {
    fn test_allocate(bytes: usize) -> bool;
    fn test_free(refused: bool);
}
struct Heap;
unsafe impl GlobalAlloc for Heap {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        // The plan double counts its own creation.
        if layout.align() != PLAN && !test_allocate(layout.size()) {
            test_free(true);
            return std::ptr::null_mut();
        }
        let out = System.alloc(layout);
        out.write_bytes(0xa5, layout.size());
        out
    }
    unsafe fn dealloc(&self, at: *mut u8, layout: Layout) {
        if layout.align() != PLAN {
            test_free(false);
        }
        System.dealloc(at, layout);
    }
}
#[global_allocator]
static HEAP: Heap = Heap;

mod xp_core {
    pub mod textm {
        pub mod native {
            pub struct Engine;
            impl Engine {
                pub unsafe fn new((): ()) -> Self {
                    Self
                }
                pub fn width(&self, font: i32, text: &[u8], bold: u8, direction: i32) -> i32 {
                    extern "C" {
                        fn test_width(text: *const u8, bold: i32) -> i32;
                    }
                    assert!(font == 12 && direction == -1);
                    unsafe {
                        // Every label in this test ends with a terminator.
                        assert_eq!(*text.as_ptr().add(text.len()), 0);
                        test_width(text.as_ptr(), bold.into())
                    }
                }
            }
        }
    }
    pub mod glyph {
        include!("glyph.rs");
    }
}
mod display_source {
    include!("display_source.rs");
}
mod font_registry {
    use core::sync::atomic::AtomicU32;
    pub struct Registry {
        pub generation: *const AtomicU32,
    }
    pub struct Owner {
        pub registry: Registry,
    }
    unsafe impl Sync for Owner {}
    extern "C" {
        static test_generation: AtomicU32;
    }
    pub static OWNER: Owner = Owner {
        registry: Registry {
            generation: &raw const test_generation,
        },
    };
}
use font_registry::Owner;
mod font_sd {
    extern "C" {
        fn test_sd() -> bool;
    }
    pub struct Control;
    pub unsafe fn control(_: *const crate::Owner) -> Control {
        Control
    }
    impl Control {
        pub fn face(&self, font: i32) -> Option<()> {
            assert_eq!(font, 12);
            unsafe { test_sd() }.then_some(())
        }
    }
}
mod font_runtime {
    pub mod screen {
        use crate::{ui_plan::Plan, Owner};
        use core::ffi::c_void;
        mod c {
            use core::ffi::c_void;
            extern "C" {
                pub fn xp_font_screen_pin_resident(_: *const c_void) -> bool;
                pub fn xp_font_screen_end(_: *const c_void) -> bool;
                pub fn xp_font_screen_load_pixels(
                    _: *const c_void,
                    mode: u8,
                    plan: *mut c_void,
                ) -> i32;
            }
        }
        unsafe fn xp_font_screen_pin_resident(owner: *const Owner) -> bool {
            c::xp_font_screen_pin_resident(owner.cast())
        }
        unsafe fn xp_font_screen_end(owner: *const Owner) -> bool {
            c::xp_font_screen_end(owner.cast())
        }
        include!("pixel_check.rs");
        #[derive(PartialEq)]
        #[repr(i32)]
        pub enum ScreenPixels {
            Failed,
            Reloaded,
            Bound,
            Degraded,
        }
        pub unsafe fn xp_font_screen_load_pixels(
            owner: *const Owner,
            mode: u8,
            plan: *mut c_void,
        ) -> ScreenPixels {
            let plan = plan
                .cast::<Plan>()
                .as_ref()
                .map_or(core::ptr::null_mut(), |p| p.0);
            let result = c::xp_font_screen_load_pixels(owner.cast(), mode, plan);
            extern "C" {
                static test_admissions: [i32; 4];
            }
            match test_admissions.iter().position(|v| *v == result).unwrap() {
                0 => ScreenPixels::Failed,
                1 => ScreenPixels::Reloaded,
                2 => ScreenPixels::Bound,
                _ => ScreenPixels::Degraded,
            }
        }
    }
}
mod page_render {
    pub mod direct {
        use crate::xp_core::glyph::GlyphTarget;
        pub struct Target {
            pub glyphs: GlyphTarget,
        }
        extern "C" {
            fn test_target(out: *mut GlyphTarget);
        }
        pub unsafe fn xp_native_render_target(out: *mut Target) -> u8 {
            test_target(&raw mut (*out).glyphs);
            1
        }
    }
}
mod ui_plan {
    use crate::xp_core::glyph::{Clip, GlyphTarget};
    use core::{ffi::c_void, ptr};
    #[repr(align(64))]
    pub struct Plan(pub *mut c_void);
    mod c {
        use super::*;
        extern "C" {
            pub fn xp_ui_plan_create(w: u16, h: u16, budget: usize) -> *mut c_void;
            pub fn xp_ui_plan_drop(_: *mut c_void);
            pub fn xp_ui_plan_bytes(_: *const c_void) -> usize;
            pub fn xp_ui_plan_ready(_: *const c_void) -> bool;
            pub fn xp_ui_plan_replay(_: *const c_void, _: *const GlyphTarget) -> bool;
            pub fn test_shape(
                _: *mut c_void,
                kind: u8,
                x: i32,
                y: i32,
                w: i32,
                h: i32,
                width: i32,
                paint: i32,
            );
            pub fn xp_font_files_begin(_: *const c_void) -> bool;
            pub fn xp_font_files_cancel(_: *const c_void);
        }
    }
    impl Drop for Plan {
        fn drop(&mut self) {
            unsafe { c::xp_ui_plan_drop(self.0) }
        }
    }
    pub unsafe fn xp_ui_plan_create(w: u16, h: u16, budget: usize) -> *mut Plan {
        let plan = c::xp_ui_plan_create(w, h, budget);
        if plan.is_null() {
            return ptr::null_mut();
        }
        Box::into_raw(Box::new(Plan(plan)))
    }
    pub unsafe fn xp_ui_plan_bytes(p: &Plan) -> usize {
        c::xp_ui_plan_bytes(p.0)
    }
    pub unsafe fn xp_ui_plan_ready(p: &Plan) -> bool {
        c::xp_ui_plan_ready(p.0)
    }
    pub unsafe fn xp_ui_plan_replay(p: &Plan, t: &GlyphTarget) -> bool {
        c::xp_ui_plan_replay(p.0, t)
    }
    pub unsafe fn xp_ui_plan_shape(
        p: &mut Plan,
        command: &xp_ui::scene::Command,
        clip: Clip,
        _: u8,
    ) {
        use xp_ui::scene::Kind;
        assert_eq!(clip.right, 77);
        let r = command.rect;
        let (kind, width) = match command.kind {
            k if k == Kind::Fill as u8 => (b'F', command.radius),
            k if k == Kind::Stroke as u8 => (b'S', command.width),
            _ => unreachable!(),
        };
        let [x, y, w, h] = [r.x, r.y, r.w, r.h].map(i32::from);
        c::test_shape(p.0, kind, x, y, w, h, width.into(), command.paint.into());
    }
    pub mod files {
        use crate::Owner;
        pub unsafe fn xp_font_files_begin(owner: *const Owner) -> bool {
            super::c::xp_font_files_begin(owner.cast())
        }
        pub unsafe fn xp_font_files_cancel(owner: *const Owner) {
            super::c::xp_font_files_cancel(owner.cast())
        }
    }
}

mod app {
    pub(crate) mod stable_owner;
    pub mod text_paint {
        extern "C" {
            fn test_flash(text: *const u8) -> bool;
        }
        pub struct Facts {
            pub flash: unsafe extern "C" fn(*const u8) -> bool,
        }
        pub static XP_APP_TEXT_FACTS: Facts = Facts { flash: test_flash };
    }
    pub struct FontOwner;
    impl FontOwner {
        pub fn get(&self) -> *const core::ffi::c_void {
            (&raw const crate::font_registry::OWNER).cast()
        }
    }
    pub struct Resources {
        pub font_owner: FontOwner,
        pub refresh: unsafe fn(u8),
        pub popup_facts: unsafe fn(*mut popup::Facts),
    }
    impl Resources {
        pub unsafe fn text_provider(&self) {}
        pub unsafe fn line_height(&self, font: i32) -> i32 {
            extern "C" {
                fn test_line() -> i32;
            }
            assert_eq!(font, 12);
            test_line()
        }
    }
    pub struct App {
        pub resources: &'static Resources,
        pub epub: &'static epub::abi::XpEpubLeaves,
    }
    unsafe fn refresh(kind: u8) {
        extern "C" {
            fn test_refresh();
        }
        assert_eq!(kind, xp_ui::scene::Refresh::Fast as u8);
        test_refresh();
    }
    static APP: App = App {
        resources: &Resources {
            font_owner: FontOwner,
            refresh,
            popup_facts: popup::read,
        },
        epub: &epub::abi::LEAVES,
    };
    pub fn app() -> Option<&'static App> {
        Some(&APP)
    }
    pub mod popup {
        use crate::{
            page_render::direct::{xp_native_render_target, Target},
            xp_core,
        };
        use core::{ffi::c_void, mem::MaybeUninit, ptr};
        use xp_ui::{
            dictionary::popup::{Bounds, Layout},
            scene::{Command, Kind, Rect},
        };
        pub unsafe fn read(out: *mut Facts) {
            extern "C" {
                fn test_facts(out: *mut i32);
            }
            let mut v = [0; 15];
            test_facts(v.as_mut_ptr());
            *out = Facts {
                layout: Layout {
                    screen: Rect {
                        x: 0,
                        y: 0,
                        w: v[0] as i16,
                        h: v[1] as i16,
                    },
                    font: 12,
                    top_ratio: f32::from_bits(v[2] as u32),
                    margin_x: v[3] as i16,
                    margin_y: v[4] as i16,
                    frame: v[5] as i16,
                    radius: v[6] as i16,
                    text_y: v[7] as i16,
                    bold: v[8] as u8,
                    inverted: v[9] as u8,
                    ..Default::default()
                },
                progress_height: v[10] as i16,
                progress_outline: v[11] as u8,
                progress_clamp: v[12] as u8,
                progress_fill_black: v[13] as u8,
                progress_outline_black: v[14] as u8,
            };
        }
        unsafe fn target() -> (Target, bool) {
            let mut out = MaybeUninit::uninit();
            xp_native_render_target(out.as_mut_ptr());
            (out.assume_init(), true)
        }
        struct Run;
        impl Run {
            fn new(_: &Target, cache: bool) -> Self {
                assert!(cache);
                Self
            }
            unsafe fn paint_styled(
                &self,
                font: i32,
                x: i32,
                y: i32,
                text: &[u8],
                bold: u8,
                black: bool,
                plan: *mut c_void,
            ) {
                extern "C" {
                    fn test_text(
                        plan: *mut c_void,
                        font: i32,
                        x: i32,
                        y: i32,
                        text: *const u8,
                        bold: i32,
                        black: i32,
                    );
                }
                let plan = (*plan.cast::<crate::ui_plan::Plan>()).0;
                test_text(plan, font, x, y, text.as_ptr(), bold.into(), black.into());
            }
        }
        include!("popup.rs");
    }
    pub mod scene {
        pub mod shown_list {
            use core::ffi::c_void;
            type Raw = *mut c_void;
            include!("sleep_flag.rs");
        }
        pub mod list {
            use core::ffi::c_void;
            type Raw = *mut c_void;
            include!("list.rs");
        }
    }
    pub mod epub {
        pub mod abi {
            use super::render_resources::physical::Query;
            use crate::display_source::DisplaySource;
            pub struct XpEpubLeaves {
                pub render_orientation: unsafe extern "C" fn(u8),
            }
            extern "C" {
                fn test_turn(orientation: u8);
                fn test_inverted() -> bool;
                fn test_uc8279() -> bool;
                fn test_source(source: *mut DisplaySource) -> bool;
            }
            pub static LEAVES: XpEpubLeaves = XpEpubLeaves {
                render_orientation: test_turn,
            };
            impl XpEpubLeaves {
                pub fn query(&self, query: Query) -> u32 {
                    unsafe {
                        match query {
                            Query::Inverted => test_inverted().into(),
                            Query::IsUc8279 => test_uc8279().into(),
                        }
                    }
                }
                pub fn source(&self, source: *mut DisplaySource) -> bool {
                    unsafe { test_source(source) }
                }
            }
        }
        pub mod band_geometry {
            include!("band_geometry.rs");
        }
        pub mod book_owner {
            pub mod log {
                use core::fmt::Write;
                struct Line([u8; 128], usize);
                impl Write for Line {
                    fn write_str(&mut self, text: &str) -> core::fmt::Result {
                        self.0[self.1..self.1 + text.len()].copy_from_slice(text.as_bytes());
                        self.1 += text.len();
                        Ok(())
                    }
                }
                pub fn message(
                    _: &crate::app::epub::abi::XpEpubLeaves,
                    severity: u8,
                    origin: &[u8],
                    args: core::fmt::Arguments,
                ) {
                    extern "C" {
                        fn test_log(severity: i32, text: *const u8);
                    }
                    assert_eq!(origin, b"FBF");
                    let mut line = Line([0; 128], 0);
                    line.write_fmt(args).unwrap();
                    unsafe { test_log(severity.into(), line.0.as_ptr()) };
                }
            }
        }
        pub mod render_resources {
            pub mod physical {
                pub trait Physical {}
                pub enum Query {
                    Inverted,
                    IsUc8279,
                }
            }
            include!("labels.rs");
        }
        pub mod render {
            pub(super) mod pages {
                use crate::app::epub::band_geometry::BandGeometry;
                use core::{alloc::Layout, ptr::NonNull};
                extern crate alloc;
                include!("strip.rs");
            }
            pub mod actions;

            use super::render_resources::ActionLabels;
            use crate::app::scene::list::Use;
            use core::ffi::c_void;
            extern "C" {
                fn test_page(
                    _: *mut c_void,
                    _: Use,
                    _: *mut c_void,
                    _: *mut c_void,
                    _: bool,
                ) -> bool;
                fn test_labels(owner: *mut c_void, out: *mut ActionLabels);
                fn test_remember(owner: *mut c_void, labels: *const ActionLabels) -> bool;
            }
            unsafe fn remember(owner: *mut c_void, labels: &ActionLabels) -> bool {
                test_remember(owner, labels)
            }
            #[no_mangle]
            unsafe extern "C" fn test_rust_root(
                owner: *mut c_void,
                visit: Use,
                context: *mut c_void,
                out: *mut c_void,
                repeat: bool,
            ) -> bool {
                let mut labels = ActionLabels::default();
                test_labels(owner, &mut labels);
                let source = actions::Source {
                    owner,
                    root: test_rust_root,
                    page: test_page,
                    labels,
                    remember,
                };
                actions::replay(&source, visit, context, out, repeat)
            }
        }
    }
}
