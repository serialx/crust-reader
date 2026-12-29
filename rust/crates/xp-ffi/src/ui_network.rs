#[cfg(not(crust_shipping))]
use xp_ui::{
    ffi::{Buffer, SceneView},
    model::Input,
    network::{ffi, usb, usb_view},
};

/// # Safety
/// State and services are aligned, live and disjoint. Callbacks must not reenter
/// with the working state; publishing a separate model copy is permitted.
#[cfg(not(crust_shipping))]
#[no_mangle]
#[inline(never)]
pub unsafe extern "C" fn xp_ui_network_usb_run(
    state: *mut usb::State,
    services: *const usb::Services,
    event: u8,
    input: *const Input,
    home: u8,
) {
    unsafe { ffi::usb_run(state, services, event, input, home) }
}
/// # Safety
/// All descriptors are aligned and disjoint; commands are exclusively writable.
/// Text callbacks borrow resources for this call without retaining pointers.
#[cfg(not(crust_shipping))]
#[no_mangle]
#[inline(never)]
pub unsafe extern "C" fn xp_ui_network_usb_view(
    state: *const usb::State,
    layout: *const usb_view::Layout,
    texts: *const usb_view::TextServices,
    buffer: *const Buffer,
    out: *mut SceneView,
) -> u8 {
    unsafe { ffi::usb_view(state, layout, texts, buffer, out) }
}

#[cfg(not(crust_shipping))]
use xp_ui::network::{calibre, calibre_view};
/// # Safety
/// Descriptors live and disjoint; callbacks do not reenter state.
#[cfg(not(crust_shipping))]
#[no_mangle]
#[inline(never)]
pub unsafe extern "C" fn xp_ui_network_calibre_run(
    state: *mut calibre::State,
    services: *const calibre::Services,
    event: u8,
    input: *const Input,
    value: u8,
) {
    unsafe { ffi::calibre_run(state, services, event, input, value) }
}
/// # Safety
/// Descriptors live and disjoint; command storage exclusively borrowed.
#[cfg(not(crust_shipping))]
#[no_mangle]
#[inline(never)]
pub unsafe extern "C" fn xp_ui_network_calibre_view(
    state: *const calibre::State,
    layout: *const calibre_view::Layout,
    now: u32,
    buffer: *const Buffer,
    out: *mut SceneView,
) -> u8 {
    unsafe { ffi::calibre_view(state, layout, now, buffer, out) }
}

#[cfg(not(crust_shipping))]
use xp_ui::network::{web, web_view};
/// # Safety
/// Descriptors aligned, live and disjoint; callbacks do not reenter run.
#[cfg(not(crust_shipping))]
#[no_mangle]
#[inline(never)]
pub unsafe extern "C" fn xp_ui_network_web_run(
    state: *mut web::State,
    services: *const web::Services,
    event: u8,
    value: u8,
) {
    unsafe { ffi::web_run(state, services, event, value) }
}
/// # Safety
/// Descriptors aligned, live and disjoint; latch exclusively borrowed.
#[cfg(not(crust_shipping))]
#[no_mangle]
#[inline(never)]
pub unsafe extern "C" fn xp_ui_network_web_cancel(
    latch: *mut u8,
    input: *const Input,
    home: u8,
) -> u8 {
    unsafe { ffi::web_cancel(latch, input, home) }
}
/// # Safety
/// Descriptors aligned, live and disjoint; commands exclusively borrowed.
#[cfg(not(crust_shipping))]
#[no_mangle]
#[inline(never)]
pub unsafe extern "C" fn xp_ui_network_web_view(
    state: *const web::State,
    layout: *const web_view::Layout,
    buffer: *const Buffer,
    out: *mut SceneView,
) -> u8 {
    unsafe { ffi::web_view(state, layout, buffer, out) }
}

// Calibre publishes progress only while received <= total. The native scene
// stamps these same primitives into a recording plan or the live framebuffer.
#[repr(C)]
#[derive(Default)]
pub struct Progress {
    pub(crate) outline: xp_ui::scene::Rect,
    pub(crate) fill: xp_ui::scene::Rect,
    pub(crate) label_y: i16,
    pub(crate) label: [u8; 5],
}

#[no_mangle]
pub extern "C" fn xp_ui_network_calibre_progress(
    r: xp_ui::scene::Rect,
    received: u32,
    total: u32,
) -> Progress {
    use xp_ui::scene::Rect;
    if total == 0 || received > total {
        return Progress::default();
    }
    let percent = (u64::from(received) * 100 / u64::from(total)) as i32;
    let mut label = [0; 5];
    let mut n = 0;
    for place in [100, 10, 1] {
        if percent >= place || place == 1 {
            label[n] = b'0' + (percent / place % 10) as u8;
            n += 1;
        }
    }
    label[n] = b'%';
    Progress {
        outline: r,
        fill: Rect {
            x: r.x + 2,
            y: r.y + 2,
            w: ((i32::from(r.w) - 4) * percent / 100) as i16,
            h: r.h - 4,
        },
        label_y: r.y + r.h + 15,
        label,
    }
}
