//! Export the calls that the screens and the selector make after the switch.
#![allow(dead_code)]
type Raw = *mut core::ffi::c_void;

#[path = "display_source.rs"]
mod display_source;
mod glyph {
    include!("glyph.inc");
}
mod list {
    include!("list.inc");
}
mod physical;
mod publication;

use core::ffi::c_void;
use publication::{Capture, Labels, Publication, Sample};

#[no_mangle]
unsafe extern "C" fn p22_publish(
    storage: Raw,
    owner: *const c_void,
    capture: Capture,
    sample: Option<&Sample>,
    lookup: bool,
) {
    publication::publish(storage, owner, capture, sample, lookup)
}
#[no_mangle]
unsafe extern "C" fn p22_submit(
    selection: *const c_void,
    definition: *const c_void,
    popup: Raw,
    selected: i32,
) -> bool {
    publication::submit(selection, definition, popup, selected)
}
#[no_mangle]
unsafe extern "C" fn p22_forget_options(definition: *const c_void, popup: Raw) {
    publication::forget_options(definition, popup)
}
#[no_mangle]
extern "C" fn p22_record_bytes() -> usize {
    size_of::<Publication>()
}
#[no_mangle]
unsafe extern "C" fn p22_state(storage: Raw, labels: &mut Labels, selection: &mut i32) -> Raw {
    let page = &*storage.cast::<Publication>();
    *labels = page.labels;
    *selection = page.selection;
    page.options
}
