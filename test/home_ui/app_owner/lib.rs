// SAFETY(unsafe_code): The host-only app harness lends mock activities and test buffers to synchronous reader calls.
#![feature(optimize_attribute, stmt_expr_attributes)]
use std::process::abort;
// Home never serializes settings. The included writer needs its sink signature.
extern crate self as crust_sys;
pub type SettingsSpan = unsafe extern "C" fn(*mut core::ffi::c_void, usize) -> *mut u8;
// The application and runtime callbacks share one nonrecursive lock.
extern crate self as crust_platform;
fn set_model(held: bool) {
    std::thread_local! { static HELD: std::cell::Cell<bool> = const { std::cell::Cell::new(false) }; }
    assert_ne!(HELD.replace(held), held);
}
fn model_lock() -> impl Drop {
    struct Guard;
    impl Drop for Guard {
        fn drop(&mut self) {
            set_model(false);
        }
    }
    set_model(true);
    Guard
}
// Compile the production application bridge with the host allocator and test runtime.
#[path = "../../../rust/crates/xp-ffi/src/sync/account.rs"]
mod account;
#[path = "../../../rust/crates/xp-ffi/src/app/mod.rs"]
pub mod app;
#[path = "../../../rust/crates/xp-ffi/src/hal/mod.rs"]
mod hal;
#[path = "../../../rust/crates/xp-ffi/src/sync/protocol.rs"]
mod protocol;
#[path = "../../../rust/crates/xp-ffi/src/ui_reader.rs"]
mod ui_reader;
mod sync {
    pub(crate) use super::account::{clippings, filename, history_filename};
    pub(crate) use super::protocol;
}
#[path = "../../../rust/crates/xp-ffi/src/bitmap.rs"]
mod bitmap;
#[path = "../../../rust/crates/xp-ffi/src/image.rs"]
mod image;
#[path = "../../../rust/crates/xp-ffi/src/png.rs"]
mod png;
/// This fixture opens no BMP file or native XTC cover.
mod bitmap_file {
    macro_rules! absent {
        ($($name:ident)*) => { $(
            #[no_mangle]
            extern "C" fn $name() { panic!(concat!("unexpected ", stringify!($name), " in Home")) }
        )* };
    }
    // Home never starts a card rebuild in this fixture.
    absent!(
        xp_card_close xp_card_debug xp_card_directory xp_card_drop
        xp_card_error xp_card_exists xp_card_free xp_card_incomplete
        xp_card_info xp_card_rejected xp_card_missing xp_card_mkdir xp_card_name
        xp_card_next xp_card_now xp_card_number xp_card_open
        xp_card_position xp_card_read xp_card_read_error xp_card_read_open xp_card_remove xp_card_rmdir
        xp_card_rename xp_card_rewind xp_card_seek xp_card_short
        xp_card_size xp_card_sort xp_card_stage_failed xp_card_summary
        xp_card_time xp_card_unchanged xp_card_unsorted xp_card_write
        xp_card_write_open xp_card_yield xp_card_zeroed xp_test_card_metadata
    );
    absent!(xp_native_bitmap_byte xp_native_bitmap_close xp_native_bitmap_is_open xp_native_bitmap_log
        xp_native_bitmap_open xp_native_bitmap_read xp_native_bitmap_seek xp_native_bitmap_skip);
    absent!(xp_xtc_image_exists xp_xtc_image_open_source xp_xtc_image_open_output
        xp_xtc_image_available xp_xtc_image_read xp_xtc_image_write xp_xtc_read_prefix);
}
#[path = "../../../rust/crates/xp-ffi/src/ble.rs"]
mod ble;
#[path = "../../../rust/crates/xp-ffi/src/ble_runtime.rs"]
mod ble_runtime;
#[path = "../../../rust/crates/xp-ffi/src/book_cache.rs"]
mod book_cache;
#[path = "../../../rust/crates/xp-ffi/src/book_css.rs"]
mod book_css;
#[path = "../../../rust/crates/xp-ffi/src/book_io.rs"]
mod book_io;
#[path = "../../../rust/crates/xp-ffi/src/book_limits.rs"]
mod book_limits;
#[path = "../../../rust/crates/xp-ffi/src/book_policy.rs"]
mod book_policy;
#[path = "../../../rust/crates/xp-ffi/src/chapter.rs"]
mod chapter;
#[path = "../../../rust/crates/xp-ffi/src/css.rs"]
mod css;
#[path = "../../../rust/crates/xp-ffi/src/pkg.rs"]
mod pkg;
#[path = "../../../rust/crates/xp-ffi/src/xtc_owner/mod.rs"]
mod xtc_owner;
// Script reader transitions independently of the in-memory HAL engine oracle.
mod dictionary {
    #[repr(C)]
    pub struct Request {
        open: bool,
        needs_index: bool,
        code: u8,
    }
    pub fn result(open: bool, needs_index: bool, code: u8) -> Request {
        Request {
            open,
            needs_index,
            code,
        }
    }
    use core::{cell::Cell, ffi::c_void};
    fn unexpected() -> Request {
        panic!("unexpected dictionary lookup")
    }
    std::thread_local! {
        pub static OPEN: Cell<fn() -> Request> = const { Cell::new(unexpected) };
        pub static INDEX: Cell<fn() -> Request> = const { Cell::new(unexpected) };
        pub static FIND: Cell<fn() -> Request> = const { Cell::new(unexpected) };
        pub static NESTED: Cell<fn() -> Request> = const { Cell::new(unexpected) };
    }
    pub unsafe fn open(_: *mut c_void) -> bool {
        OPEN.get()().open
    }
    pub unsafe fn index(_: *mut c_void, build: bool) -> u8 {
        let request = INDEX.get()();
        if build {
            request.code
        } else {
            u8::from(request.needs_index)
        }
    }
    pub unsafe fn find(_: *mut c_void) -> u8 {
        FIND.get()().code
    }
    pub unsafe fn nested(_: *mut c_void, _: u8, _: *mut c_void, _: crate::app::abi::Text) -> u8 {
        NESTED.get()().code
    }
    // Home does not list the dictionary folders.
    pub mod registry {
        pub enum Registry {}
        impl Registry {
            pub fn discover(&self) -> bool {
                panic!("unexpected dictionary scan in Home")
            }
        }
    }
}
#[path = "../../../rust/crates/xp-ffi/src/json.rs"]
mod ffi_json;
#[path = "../../../rust/crates/xp-ffi/src/i18n.rs"]
mod i18n;
#[path = "../../../rust/crates/xp-ffi/src/library.rs"]
mod library;
#[path = "../../../rust/crates/xp-ffi/src/section_cache.rs"]
mod section_cache;
#[path = "../../../rust/crates/xp-ffi/src/system_items.rs"]
mod system_items;
mod json {
    pub(crate) use super::ffi_json::*;
    #[cfg(test)]
    pub(crate) use xp_core::json::{number, reader};
}
#[cfg(test)]
use xp_core::{utf8, xml};
#[cfg(test)]
#[path = "../../../rust/crates/xp-core/src/catalog_list/mod.rs"]
mod catalog_list;
#[path = "../../../rust/crates/xp-ffi/src/json_value.rs"]
mod json_value;
#[cfg(test)]
#[path = "../../../rust/crates/xp-core/src/opds/mod.rs"]
mod opds;
#[path = "../../../rust/crates/xp-ffi/src/saved_json.rs"]
mod saved_json;
#[path = "../../../rust/crates/xp-ffi/src/settings.rs"]
mod settings;

/// # Safety
/// Nonempty input must point to `len` readable bytes for this call.
pub unsafe extern "C" fn xp_crc32(data: *const u8, len: usize) -> u32 {
    let bytes = if len == 0 {
        &[]
    } else {
        core::slice::from_raw_parts(data, len)
    };
    xp_core::crc32(bytes)
}

#[path = "../../../rust/crates/xp-ffi/src/display/source.rs"]
mod display_source;
#[path = "../../../rust/crates/xp-ffi/src/page_plan/storage.rs"]
mod page_plan_storage;
extern crate alloc;
#[cfg(test)]
pub(crate) use catalog_policy::plugin::sidecar;
#[cfg(not(test))]
#[path = "../../../rust/crates/xp-ffi/src/plugin/sidecar.rs"]
pub(crate) mod sidecar;
#[cfg(test)]
use plugin::catalog_policy::{self, http_transfer, json_slice, web_jobs};
#[path = "."]
mod plugin {
    // The production drain restricts its I/O to descendants of crate::plugin.
    // Keep event delivery in Home trapped while testing the real catalog policy.
    #[cfg(test)]
    #[path = "../../../rust/crates/xp-ffi/src"]
    pub(crate) mod catalog_policy {
        pub mod http_transfer;
        pub mod json_slice;
        pub mod plugin;
        pub mod web_jobs {
            pub mod paths;
        }
    }
    #[cfg(test)]
    pub(crate) use self::catalog_policy::plugin::{drain::catalog_fixture, xp_plugin_picker};
    pub(crate) use super::sidecar;
    pub mod drain {
        pub(crate) fn after_join() {
            panic!("unexpected plugin drain in Home")
        }
    }
    // Home does not load the settings, which can look for plugins.
    pub struct Roots;
    #[allow(non_upper_case_globals)]
    pub static xp_plugin_roots: Roots = Roots;
    pub mod scan_oracle {
        #[cfg(test)]
        pub(crate) use super::catalog_policy::plugin::scan_oracle::{
            xp_plugin_subscriptions, Subscriptions,
        };
        pub enum Locations {}
        pub unsafe fn xp_plugin_scan(_: *const Locations, _: bool) -> bool {
            panic!("unexpected plugin scan in Home")
        }
    }
    // This fixture traps plugin queries; the reader-menu composition supplies the live table.
    pub enum Subscriber {}
    pub enum Event {
        ReaderSession = 2,
    }
    pub unsafe fn has_event_subscriber(_: *const [Subscriber; 8]) -> bool {
        panic!("unexpected reader menu subscription query")
    }
    pub unsafe fn xp_plugin_any(_: *const [Subscriber; 8], _: u32) -> bool {
        panic!("unexpected reader session subscription query")
    }
}
mod font_registry {
    pub(crate) unsafe fn acquire_bidi() -> *mut xp_core::bidi::Workspace {
        panic!("unexpected definition selection in Home")
    }
    pub(crate) unsafe fn xp_native_bidi_release() {
        panic!("unexpected definition selection in Home")
    }
    pub(crate) enum Owner {}
    impl Owner {
        pub(crate) unsafe fn data(
            _: *const Self,
            _: i32,
            _: u8,
        ) -> *const xp_core::font::raw::FontData {
            panic!("owner fixture must use its scene observer");
        }
    }
}
mod font_runtime {
    pub(crate) unsafe fn begin(_: *const core::ffi::c_void) {
        panic!("owner fixture must use its scene observer");
    }
    pub(crate) unsafe fn finish(_: *const core::ffi::c_void) {
        panic!("owner fixture must use its scene observer");
    }
    pub(crate) unsafe fn scanning(_: *const core::ffi::c_void) -> u8 {
        panic!("owner fixture must use its scene observer");
    }
}
mod page_render {
    pub use crate::page_plan_storage::Plan;
    pub mod images {
        use core::ffi::c_void;
        type Stream = unsafe fn(
            *mut c_void,
            &[u8],
            xp_core::book::io::Sink,
            *mut c_void,
            bool,
        ) -> Result<bool, ()>;
        pub(crate) unsafe fn preserve_polarity(
            _: &super::direct::Target,
            _: i32,
            _: i32,
            _: i32,
            _: i32,
        ) {
            panic!("owner fixture must use its scene observer");
        }
        pub(crate) unsafe fn supported(_: &[u8]) -> bool {
            panic!("owner fixture must not probe images");
        }
        pub(crate) unsafe fn dimensions(_: &[u8], _: &mut u16, _: &mut u16) -> u8 {
            panic!("owner fixture must not probe images");
        }
        pub(crate) unsafe fn needs_decode(_: &[u8], _: i32, _: i32) -> bool {
            panic!("owner fixture cannot query page images")
        }
        pub(crate) unsafe fn set_extractor(_: *mut c_void, _: Option<Stream>) {
            panic!("owner fixture must use its book observer");
        }
    }
    pub mod direct {
        use core::{cell::Cell, ffi::c_void};
        #[repr(C)]
        pub(crate) struct Target {
            pub glyphs: xp_core::glyph::GlyphTarget,
            pub fonts: *const c_void,
            pub native: *mut c_void,
            pub inverted: u8,
        }
        pub(crate) unsafe fn xp_native_render_target(_: *mut Target) -> u8 {
            panic!("owner fixture must use its scene observer");
        }
        pub(crate) unsafe fn paint(_: &[u8], _: &Target, _: &Request) -> u32 {
            panic!("owner fixture must use its scene observer");
        }
        // Only the ownership contract is observed in this fixture.
        #[allow(dead_code)]
        pub(crate) struct Request {
            pub font: i32,
            pub x: i32,
            pub y: i32,
            pub mode: u8,
            pub plan: *mut super::Plan,
            pub bounds: *mut c_void,
            pub count: usize,
            pub prepare: u8,
            pub dither_images: u8,
        }
        type Paint = fn(&[u8]);
        thread_local! { static OBSERVER: Cell<Option<Paint>> = const { Cell::new(None) }; }
        #[cfg(feature = "app-test")]
        pub(crate) fn observe(paint: Paint) {
            OBSERVER.with(|v| v.set(Some(paint)));
        }
        pub unsafe fn paint_current(bytes: &[u8], font: i32, x: i32, y: i32, mode: u8) -> u32 {
            paint_request_current(
                bytes,
                &Request {
                    font,
                    x,
                    y,
                    mode,
                    plan: core::ptr::null_mut(),
                    bounds: core::ptr::null_mut(),
                    count: 0,
                    prepare: 0,
                    dither_images: 0,
                },
            )
        }
        pub(crate) unsafe fn paint_request_current(bytes: &[u8], _: &Request) -> u32 {
            assert!(xp_core::page::Page::open(bytes).is_ok());
            OBSERVER.with(|v| {
                if let Some(paint) = v.get() {
                    paint(bytes)
                }
            });
            0
        }
    }
}

// This owner fixture injects status/popup callbacks; pixel tests use the real painter.
mod text_run {
    use crate::page_render::direct::Target;
    pub(crate) struct Run<'a> {
        pub(crate) target: &'a Target,
    }
    impl<'a> Run<'a> {
        pub(crate) unsafe fn new(_: &'a Target, _: bool) -> Self {
            panic!("owner fixture must use its status callback");
        }
        pub(crate) fn width(&self, _: i32, _: &[u8]) -> i32 {
            panic!("owner fixture must use its status callback");
        }
        pub(crate) fn width_styled(&self, _: i32, _: &[u8], _: u8) -> i32 {
            panic!("owner fixture must use its popup callback");
        }
        pub(crate) unsafe fn height(&self, _: i32) -> i32 {
            panic!("owner fixture must use its status callback");
        }
        pub(crate) unsafe fn battery_y(&self, _: i32, _: i32, _: i32) -> i32 {
            panic!("owner fixture must use its status callback");
        }
        pub(crate) unsafe fn draw(&self, _: i32, _: i32, _: i32, _: &[u8]) {
            panic!("owner fixture must use its status callback");
        }
        pub(crate) unsafe fn draw_styled(&self, _: i32, _: i32, _: i32, _: &[u8], _: u8, _: bool) {
            panic!("owner fixture must use its popup callback");
        }
    }
}

mod assets {
    pub(crate) unsafe fn xp_assets_image_reset(_: bool) {
        // This UI owner fixture has no image resources.
    }
}

// These entry points keep the shared application dispatch linkable.
// Settings itself runs in the downstream visit tests and the shipping probe.
unsafe fn settings_metrics(_: &mut xp_ui::utility::Facts, _: &mut xp_ui::settings::view::Layout) {
    panic!("unexpected Settings layout in Home")
}
#[no_mangle]
extern "C" fn xp_settings_shell_theme_reload(_: bool) {
    panic!("unexpected Settings exit in Home")
}

#[repr(C)]
struct IconTable {
    masks: [usize; 13],
    delete: extern "C" fn() -> *const u8,
    plan: extern "C" fn() -> *mut core::ffi::c_void,
    cover: usize,
}
extern "C" fn no_delete_icon() -> *const u8 {
    panic!("unexpected keyboard paint in Home")
}
extern "C" fn no_plan() -> *mut core::ffi::c_void {
    panic!("unexpected icon paint in Home")
}
#[no_mangle]
static XP_READER_ICONS: IconTable = IconTable {
    masks: [0; 13],
    delete: no_delete_icon,
    plan: no_plan,
    cover: 0,
};
