#![feature(allocator_api, optimize_attribute, stmt_expr_attributes)]
#![no_std]

// Non-device archives link the platform host body, which supplies std and its panic runtime.
#[cfg(not(target_os = "none"))]
extern crate std;

#[cfg(all(crust_shipping, target_pointer_width = "64"))]
const fn fits<T, Storage>() -> bool {
    size_of::<T>() <= size_of::<Storage>() && align_of::<T>() <= align_of::<Storage>()
}

/// Device replay records borrow fixed wire storage. Never give a wider record that loan.
#[cfg(all(crust_shipping, target_pointer_width = "64"))]
fn require_slot<T, Storage>(name: &str) {
    if !fits::<T, Storage>() {
        std::eprintln!(
            "unserved {name}: record {}/{} exceeds slot {}/{}",
            size_of::<T>(),
            align_of::<T>(),
            size_of::<Storage>(),
            align_of::<Storage>()
        );
        std::process::exit(86);
    }
}

mod app;
#[path = "display/source.rs"]
mod display_source;

#[cfg(feature = "display-api")]
mod display;

mod bidi;
mod bitmap;
mod ble;
#[cfg(any(
    not(target_has_atomic = "ptr"),
    all(crust_shipping, target_os = "macos")
))]
mod ble_atomic;
mod ble_runtime;
mod book;
mod book_io;
mod chapter;
mod css;
mod dictionary;
mod font;
mod font_policy;
mod font_registry;
mod font_runtime;
mod font_sd;
#[cfg(feature = "complex-shaping")]
mod font_shape;
#[cfg(feature = "vector-fonts")]
mod font_vector;
mod gif;
mod glyph;
mod hal;
mod http_transfer;
// The OPDS client shares the firmware HTTP owner's module path with its host oracle.
#[cfg(not(any(test, feature = "app-test")))]
pub(crate) use xp_core::opds;
mod hyphen;
mod i18n;
mod image;
mod inflate;
mod json;
mod json_slice;
mod json_value;
mod library;
// Host archives without the dictionary HAL can still type-check the writer.
#[cfg(crust_shipping)]
mod net_log;
#[cfg_attr(
    all(feature = "app-test", not(feature = "notes-test")),
    allow(dead_code)
)]
mod notes;
mod page;
mod page_render;
mod para;
mod pkg;
#[cfg(feature = "display-uc8253")]
mod placement;
mod png;
mod saved_json;
#[cfg(feature = "display-uc8253")]
mod ui_plan;

mod book_cache;
#[cfg(not(crust_shipping))]
mod book_css;
mod book_limits;
mod book_parser;
mod book_policy;
mod book_section;
// Historical native parser/cache ABI; shipping owners call xp-core directly.
#[cfg(feature = "app-test")]
mod sdfont;
mod section;
mod section_cache;
mod settings;
mod system_items;
mod text;
mod text_run;
mod textm;
mod web;
mod web_jobs;
mod xml;
mod xtc;
mod xtc_owner;
mod zip;

pub use xp_ui::ffi;
mod ui_home;

#[cfg(all(target_os = "none", not(crust_board_panic)))]
use core::panic::PanicInfo;
#[cfg(crust_shipping)]
use crust_platform::InternalHeap;
#[cfg(not(crust_shipping))]
use crust_sys::InternalHeap;

unsafe extern "C" {
    // SAFETY: C abort terminates the process without reading caller state.
    safe fn abort() -> !;
}

#[global_allocator]
static ALLOCATOR: InternalHeap = InternalHeap;

#[cfg(all(target_os = "none", not(crust_board_panic)))]
#[panic_handler]
fn panic(_info: &PanicInfo<'_>) -> ! {
    abort()
}

#[no_mangle]
pub extern "C" fn xp_abi_version() -> u32 {
    1
}

/// # Safety
/// For nonzero len, data must point to len readable bytes in one allocation,
/// unchanged during this call. len must not exceed isize::MAX. Null is allowed
/// only for zero len. The buffer is borrowed and never retained.
#[no_mangle]
pub unsafe extern "C" fn xp_fnv1a64(data: *const u8, len: usize) -> u64 {
    let bytes = if len == 0 {
        &[]
    } else {
        core::slice::from_raw_parts(data, len)
    };
    xp_core::fnv1a64(bytes)
}

/// # Safety
/// The same buffer contract as xp_fnv1a64 applies.
#[no_mangle]
pub unsafe extern "C" fn xp_crc32(data: *const u8, len: usize) -> u32 {
    let bytes = if len == 0 {
        &[]
    } else {
        core::slice::from_raw_parts(data, len)
    };
    xp_core::crc32(bytes)
}

mod sync;

mod ota;

mod assets;
mod dictionary_ui;
mod plugin;

mod ui_settings;

mod ui_boot;

mod book_residual;

mod ui_catalog;

mod ui_koreader;
mod ui_updates;

#[cfg(feature = "app-test")]
#[path = "test_support/network_oracles.rs"]
mod legacy_network_oracles;
mod ui_network;

mod ui_reader;

// The board transport and the application share one synchronous server.
// Only the request or activity that owns the call consumes this flag.
#[cfg(crust_board_panic)]
static WEB_ALLOCATION_FAILED: core::sync::atomic::AtomicBool =
    core::sync::atomic::AtomicBool::new(false);

#[cfg(crust_board_panic)]
pub fn web_allocation_failed() {
    WEB_ALLOCATION_FAILED.store(true, core::sync::atomic::Ordering::Relaxed);
}

#[cfg(crust_board_panic)]
fn take_web_allocation_failure() -> bool {
    use core::sync::atomic::Ordering::Relaxed;
    // The single application thread sets and consumes the flag.
    let failed = WEB_ALLOCATION_FAILED.load(Relaxed);
    WEB_ALLOCATION_FAILED.store(false, Relaxed);
    failed
}
