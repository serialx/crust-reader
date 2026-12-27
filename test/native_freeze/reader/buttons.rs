// SAFETY(unsafe_code): The synthetic debounced frame lives for this synchronous call.
// Only sample the inputs in Rust. An allocating C++ choice may throw in the
// refusal sweep and must never unwind through this frame.
#![allow(dead_code)]
use core::cell::Cell;
unsafe extern "C" {
    safe fn trace_edge(key: u8, kind: u8, home: u8);
    safe fn trace_gpio(slot: u8, kind: u8) -> bool;
}
struct Latches {
    click: Cell<u8>,
}
fn xp_native_button_latches() -> Latches {
    Latches {
        click: Cell::new(0),
    }
}
fn xp_native_button_back() -> bool {
    false
}
fn xp_native_button_confirm() -> bool {
    false
}
fn xp_native_button_power_bound() -> bool {
    false
}
fn xp_native_button_layout() -> Layout {
    Layout {
        front: [0, 1, 2, 3],
        orientation: 0,
        follow: 0,
        side: 0,
        side_follow: 0,
    }
}
// The frozen MappedInputManager::mapLabels returns {d, b, a, c}.
fn xp_native_front_order() -> u32 {
    u32::from_ne_bytes([3, 1, 0, 2])
}
use trace_gpio as xp_native_button_probe;
include!("edges.inc");

#[no_mangle]
extern "C" fn trace_file_labels(labels: &mut [*const u8; 4]) {
    map_labels(labels);
}

#[no_mangle]
extern "C" fn trace_buttons(home: u8) -> u8 {
    popup(home)
}
