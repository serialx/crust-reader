//! Compile the owners for the C3 with the shipping types. The size checks are the test.
#![no_std]
// Nothing calls the owners here.
#![allow(dead_code, static_mut_refs)]
type Raw = *mut core::ffi::c_void;
extern crate alloc as std_alloc;

include!("owners.rs");
#[path = "scene.rs"]
pub mod scene;

// Lookup, definition and footnotes keep at least two idle command slots, the selector three.
const _: () = {
    use app::epub::children::lookup_bands::publication::Publication;
    assert!(size_of::<Publication>() <= 2 * size_of::<scene::Command>());
    assert!(align_of::<Publication>() <= align_of::<scene::Command>());
};
