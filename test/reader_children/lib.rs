#![allow(dead_code)]

#[path = "../../rust/crates/xp-ffi/src/json.rs"]
mod json;
#[path = "../../rust/crates/xp-ffi/src/json_value.rs"]
mod json_value;
#[path = "../../rust/crates/xp-ffi/src/saved_json.rs"]
mod saved_json;
mod app;
// This child fixture never calls the lookup resource slots.
mod dictionary {
    #[repr(C)]
    pub struct Request(pub [usize; 9]);
}
pub use app::epub::children::chapter_trace;
// The fixture's own test modules keep the flat `crate::` paths they use for the
// child modules mounted at their production depth under `app::epub::children`.
#[cfg(test)]
use app::epub::children::*;
#[cfg(test)]
use app::*;

#[cfg(test)]
use xp_ui::reader::percent;
