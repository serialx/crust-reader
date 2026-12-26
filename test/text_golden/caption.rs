// SAFETY(unsafe_code): The frozen C++ test lends valid terminated strings and callbacks for one synchronous call.
//! Host-only adapter. The ordinary firmware has no Rust export for captions.
#![allow(dead_code)]
use core::ffi::{c_char, c_void, CStr};
#[path = "../../rust/crates/xp-ui/src/network/wifi_resources/mod.rs"]
pub mod wifi_resources;
mod wifi {
    pub fn signal_strength(_: i32) -> u8 {
        unreachable!("caption used a scan row")
    }
}
mod network {
    pub use super::wifi_resources;
}
#[path = "../../rust/crates/xp-ui/src/caption.rs"]
mod caption;
#[path = "../../rust/crates/xp-ui/src/scene.rs"]
mod scene;
#[path = "../../rust/crates/xp-ui/src/theme.rs"]
mod theme;

#[no_mangle]
pub unsafe extern "C" fn render_caption(
    kind: u8,
    rect: scene::Rect,
    screen_width: i16,
    help: bool,
    left: *const c_char,
    right: *const c_char,
    ctx: *mut c_void,
    width: extern "C" fn(*mut c_void, i32, *const u8) -> i32,
    draw: extern "C" fn(*mut c_void, i32, i32, i16, i16, *const u8, *const u8),
    line: extern "C" fn(*mut c_void, scene::Rect),
) -> bool {
    let c = caption::Caption {
        rect,
        screen_width,
        theme: theme::Theme::installed(kind),
    };
    // SAFETY: the C++ caller lends both terminated labels for this call.
    let bytes = |p| unsafe { CStr::from_ptr(p).to_bytes_with_nul() };
    c.paint(
        bytes(left),
        (!right.is_null()).then(|| bytes(right)),
        help,
        |font, s| width(ctx, font, s.as_ptr()),
        |font, limit, x, y, source, text| {
            draw(ctx, font, limit, x, y, source.as_ptr(), text.as_ptr())
        },
        |r| line(ctx, r),
    )
    .is_ok()
}
