// SAFETY(unsafe_code): the variadic C++ logger consumes literal formats and matching C arguments synchronously.
//! Messages contain only device-independent status, heap values and button codes.
use super::{Heap, KeyPress, Profile, RawEdge};
use core::ffi::{c_char, CStr};

extern "C" {
    fn xp_ble_log(error: bool, format: *const c_char, ...);
}

// Only literal formats, with size_t for %zu, promoted unsigned integers for
// %u/%X and static C strings for %s. The host consumes them synchronously.
macro_rules! say {
    ($error:expr, $format:literal $(, $arg:expr)* $(,)?) => {
        // SAFETY: each private call below supplies the literal's matching C types.
        unsafe { xp_ble_log($error, $format.as_ptr() $(, $arg)*) }
    };
}

fn action(value: u8) -> &'static CStr {
    match value {
        1 => c"next",
        2 => c"prev",
        3 => c"next_chapter",
        4 => c"prev_chapter",
        5 => c"reader_menu",
        6 => c"save_quote",
        7 => c"confirm",
        8 => c"back",
        _ => c"none",
    }
}

fn edge(pressed: bool) -> &'static CStr {
    if pressed {
        c"down"
    } else {
        c"up"
    }
}

// Heap diagnostics historically pass through 32-bit fields even on a 64-bit host.
pub(super) fn skipped(transfer: bool, heap: Heap, profile: &Profile) {
    let why = if transfer {
        c"filetransfer-active"
    } else {
        c"insufficient-internal-heap"
    };
    say!(
        true,
        c"HID begin skipped (%s): free=%zu largest=%zu required_free=%zu required_largest=%zu\n",
        why.as_ptr(),
        heap.free_bytes as u32 as usize,
        heap.largest_block as u32 as usize,
        profile.start_free_bytes,
        profile.minimum_largest
    );
}

pub(super) fn begin(heap: Heap) {
    say!(
        false,
        c"HID begin heap free=%zu largest=%zu\n",
        heap.free_bytes as u32 as usize,
        heap.largest_block as u32 as usize
    );
}

pub(super) fn rolled_back(heap: Heap, profile: &Profile) {
    say!(
        true,
        c"HID begin rolled back (post-init-headroom): free=%zu largest=%zu required_largest=%zu\n",
        heap.free_bytes as u32 as usize,
        heap.largest_block as u32 as usize,
        profile.minimum_largest
    );
}

pub(super) fn kept(heap: Heap) {
    say!(
        false,
        c"HID begin kept free=%zu largest=%zu\n",
        heap.free_bytes as u32 as usize,
        heap.largest_block as u32 as usize
    );
}

pub(super) fn reconnect_not_armed() {
    say!(false, c"Bonded reader reconnect was not armed\n");
}

pub(super) fn raw(raw: RawEdge, result: u8) {
    say!(
        false,
        c"raw %u:%u=%02X %s -> %s\n",
        u32::from(raw.report_id),
        u32::from(raw.byte_index),
        u32::from(raw.value),
        edge(raw.pressed).as_ptr(),
        action(result).as_ptr()
    );
}

pub(super) fn hold(held: u8) {
    say!(false, c"raw hold -> %s\n", action(held).as_ptr());
}

pub(super) fn key(key: KeyPress, result: u8) {
    let name = match result {
        2 => c"previous",
        1 => c"next",
        _ => c"none",
    };
    say!(
        false,
        c"key 0x%02X mods 0x%02X %s -> %s\n",
        u32::from(key.keycode),
        u32::from(key.mods),
        edge(key.pressed).as_ptr(),
        name.as_ptr()
    );
}

pub(super) fn retry(attempt: u8) {
    say!(
        false,
        c"Retrying reader BLE start after memory refusal (%u)\n",
        u32::from(attempt)
    );
}

pub(super) fn start(started: bool) {
    if started {
        say!(false, c"Reader BLE start requested\n");
    } else {
        say!(
            true,
            c"Reader BLE start deferred: insufficient memory or unavailable radio\n"
        );
    }
}

pub(super) fn idle(ms: u32) {
    say!(
        false,
        c"Radio idle for %u ms with nothing connected; stopping\n",
        ms
    );
}

pub(super) fn restart(heap: Heap) {
    say!(
        false,
        c"Heap fragmented for radio: free=%u largest=%u; silent restart to reader\n",
        heap.free_bytes as u32,
        heap.largest_block as u32
    );
}

pub(super) fn build_starved(heap: Heap) {
    say!(false, c"Section build starved of heap; stopping the radio until the page is shown free=%u largest=%u\n",
         heap.free_bytes as u32, heap.largest_block as u32);
}

pub(super) fn build_stop_failed() {
    say!(true, c"Radio did not stop for the section build\n");
}
