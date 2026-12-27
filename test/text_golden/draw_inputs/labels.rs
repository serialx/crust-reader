// SAFETY(unsafe_code): Samples.cpp passes four borrowed pointers and owns the whole walk.
#![allow(dead_code)]
extern crate self as xp_ui;
mod buttons;
mod model;

#[no_mangle]
extern "C" fn xp_native_list_map_labels(labels: &mut [*const u8; 4]) {
    buttons::map_labels(labels);
}

unsafe extern "C" {
    safe fn compare_inputs() -> i32;
}

fn main() {
    assert_eq!(compare_inputs(), 0);
}
