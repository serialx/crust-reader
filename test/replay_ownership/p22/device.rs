//! Compile the owner for the C3 with the shipping types. The size checks are the test.
#![no_std]
// Nothing calls the owner here.
#![allow(dead_code)]
type Raw = *mut core::ffi::c_void;

pub mod display_source;
pub mod glyph {
    include!("glyph.inc");
}
pub mod list {
    include!("list.inc");
}
pub mod physical;
pub mod publication;
#[path = "scene.rs"]
pub mod scene;

// Lookup, definition and footnotes keep at least two idle command slots, the selector three.
const _: () = {
    assert!(size_of::<publication::Publication>() <= 2 * size_of::<scene::Command>());
    assert!(align_of::<publication::Publication>() <= align_of::<scene::Command>());
};
