//! Compile the dialog record for the C3. Its layout assertions and the storage check are the test.
#![no_std]
#[path = "recipe.rs"]
pub mod recipe;
#[path = "../../../rust/crates/xp-ui/src/scene.rs"]
pub mod scene;

use core::{ffi::c_void, ptr};
use scene::{Command, Kind};
pub type Raw = *mut c_void;
pub type Use = Option<unsafe extern "C" fn(Raw, Raw)>;
pub type Replay = unsafe extern "C" fn(Raw, Use, Raw, Raw, bool) -> bool;
pub type Receipt = [u32; 13];
#[repr(C)]
pub struct Delivery {
    pub visit: Use,
    pub context: Raw,
    pub out: Raw,
    pub repeat: bool,
    pub delivered: bool,
}

/// The fields of xp_ui::utility::Layout, taken from view.rs by check.py.
pub mod layout {
    use super::scene::Rect;
    include!("layout.rs");
}
const _: () = {
    assert!(size_of::<recipe::Shown>() <= size_of::<layout::Layout>());
    assert!(align_of::<recipe::Shown>() <= align_of::<layout::Layout>());
};
