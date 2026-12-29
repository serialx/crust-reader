// SAFETY(unsafe_code): The span points into the caller's temporary save string.
// The dictionary and plugin stand-ins stop if a complete settings file needs either.
//! Host platform for the Text Settings integration tests. Compile the same
//! owner and store modules, including the non-test save and load paths.
#![feature(stmt_expr_attributes)]
#![allow(dead_code)]
// Workspace Clippy also selects --lib for the bare-metal target.
#![cfg_attr(target_os = "none", no_std)]
#![cfg(all(not(test), not(target_os = "none")))]
extern crate self as crust_platform;
extern crate self as crust_sys;
pub type SettingsSpan = unsafe extern "C" fn(*mut core::ffi::c_void, usize) -> *mut u8;
#[path = "../../../crates/xp-ffi/src/ble.rs"]
mod ble;
#[path = "../../../crates/crust-platform/src/display_storage.rs"]
mod display_storage;
#[path = "../../../crates/xp-ffi/src/i18n.rs"]
mod i18n;
#[path = "../../../crates/xp-ffi/src/json.rs"]
mod json;
#[path = "../../../crates/xp-ffi/src/json_value.rs"]
mod json_value;
#[path = "../../../crates/xp-ffi/src/saved_json.rs"]
mod saved_json;
#[path = "../../../crates/xp-ffi/src/settings.rs"]
#[allow(unused_imports)]
mod settings;
#[path = "../../../crates/xp-ffi/src/sync/account.rs"]
mod sync;

// No folder enumeration or plugin migration during Text Settings visits.
mod dictionary {
    pub mod registry {
        #[repr(transparent)]
        pub struct Registry(u8);
        impl Registry {
            pub fn discover(&self) {
                unreachable!()
            }
        }
    }
}
mod plugin {
    pub type Roots = u8;
    #[allow(non_upper_case_globals)]
    pub static xp_plugin_roots: Roots = 0;
    pub mod scan_oracle {
        pub type Locations = u8;
        pub unsafe fn xp_plugin_scan(_: *const Locations, _: bool) -> bool {
            unreachable!()
        }
    }
}
mod app;
mod card;
mod font_sd;

pub use app::Screen;
pub use card::{begin, fail_write, file, reload};

thread_local! {
    static EVENTS: std::cell::RefCell<Vec<&'static str>> = const { std::cell::RefCell::new(Vec::new()) };
}
fn event(s: &'static str) {
    EVENTS.with_borrow_mut(|v| v.push(s));
}
pub fn events() -> Vec<&'static str> {
    EVENTS.take()
}
pub fn get(field: crust_app::settings::store::values::Field) -> u8 {
    settings::table::live().get(field)
}
pub fn family() -> Vec<u8> {
    crust_app::settings::text::Fields(settings::table::live())
        .family(&mut [0; 32])
        .to_vec()
}
