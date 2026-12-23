//! Navigation owns the last row source until it is released by the renderer.
//! Files uses bands in the diagnostic build as well as the release build.
#[cfg(not(feature = "simple-band-compare"))]
use super::menu_underlay::{self, ChapterNavigation, MenuNavigation};
use super::owned::allocate;
use core::{ffi::c_void, ptr, sync::atomic::Ordering};
extern crate alloc;

type Files = crate::app::files::presentation::Navigation<u32>;
pub(super) enum Navigation {
    Files(Files),
    Library(crate::app::library_list::session::Navigation),
    #[cfg(not(feature = "simple-band-compare"))]
    Menu(MenuNavigation),
    #[cfg(not(feature = "simple-band-compare"))]
    Chapters(ChapterNavigation),
}

extern "C" {
    fn xp_native_reader_list_handoff(slot: *const c_void, navigation: *mut c_void) -> bool;
}

pub(in crate::app) fn handoff_library(
    slot: *const c_void,
    rows: crate::app::library_list::session::Navigation,
) {
    install(slot, Navigation::Library(rows));
}
pub(in crate::app) fn handoff_files(slot: *const c_void, files: Files) {
    install(slot, Navigation::Files(files));
}

// Only read or changed under the render token. The owned navigation
// unregisters before the renderer destroys its retained rows.
// Match the original native small BSS slot. Ordinary BSS puts the word
// before the eight-byte aligned Rust globals and adds a padding gap.
#[cfg_attr(target_arch = "riscv32", unsafe(link_section = ".sbss.files_loading"))]
#[used]
static LOADING: core::sync::atomic::AtomicPtr<Navigation> =
    core::sync::atomic::AtomicPtr::new(ptr::null_mut());
pub(in crate::app) unsafe fn finish_loading() {
    if let Some(Navigation::Files(files)) = LOADING.load(Ordering::Relaxed).as_mut() {
        LOADING.store(ptr::null_mut(), Ordering::Relaxed);
        files.finish_loading();
    }
}
pub(super) fn install(slot: *const c_void, value: Navigation) {
    let Some(nav) = (unsafe { allocate(|out: *mut Navigation| out.write(value)) }) else {
        return;
    };
    let raw = alloc::boxed::Box::into_raw(nav);
    if matches!(unsafe { &*raw }, Navigation::Files(_)) {
        unsafe { finish_loading() };
        LOADING.store(raw, Ordering::Relaxed);
    }
    if !unsafe { xp_native_reader_list_handoff(slot.cast(), raw.cast()) } {
        unsafe { xp_app_reader_list_navigation_drop(raw) };
    }
}

#[no_mangle]
unsafe extern "C" fn xp_app_reader_list_navigation_drop(raw: *mut Navigation) {
    if LOADING.load(Ordering::Relaxed) == raw {
        LOADING.store(ptr::null_mut(), Ordering::Relaxed);
    }
    unsafe { drop(alloc::boxed::Box::from_raw(raw)) };
}

#[no_mangle]
unsafe extern "C" fn xp_app_reader_list_navigation_rows(
    nav: *mut Navigation,
    delivery: *mut c_void,
) -> bool {
    match unsafe { &mut *nav } {
        Navigation::Library(rows) => rows.replay(delivery),
        Navigation::Files(files) => crate::app::files::device::replay(files, delivery),
        #[cfg(not(feature = "simple-band-compare"))]
        Navigation::Menu(nav) => menu_underlay::menu_rows(nav, delivery),
        #[cfg(not(feature = "simple-band-compare"))]
        Navigation::Chapters(nav) => unsafe { nav.rows(delivery) }.unwrap_or(false),
    }
}

/// The diagnostic build paints reader lists into the buffer and publishes none of
/// them, so nothing stores this export there. Both builds share one slot list.
#[cfg(feature = "simple-band-compare")]
#[no_mangle]
unsafe extern "C" fn xp_reader_list_replay(
    _: *mut c_void,
    _: crate::app::scene::list::Use,
    _: *mut c_void,
    _: *mut c_void,
    _: bool,
) -> bool {
    false
}
