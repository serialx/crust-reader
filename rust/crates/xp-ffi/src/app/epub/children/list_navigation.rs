//! Navigation owns the last row source until it is released by the renderer.
//! Files uses bands in the diagnostic build as well as the release build.
use super::displayed;
#[cfg(not(feature = "simple-band-compare"))]
use super::{
    end::EndNavigation,
    menu_underlay::{self, ChapterNavigation, MenuNavigation},
};
use crate::app::{
    epub::{
        kept_list::{self, Receipt, Refused},
        option_popup::current_source,
    },
    scene::{
        kept::{self, Head, Operations},
        list::{xp_native_source_forget, Use},
    },
};
use core::{ffi::c_void, ptr, sync::atomic::Ordering};
#[cfg(not(feature = "simple-band-compare"))]
use xp_ui::reader_chrome::list::Screen;

type Files = crate::app::files::presentation::Navigation<u32>;
pub(super) enum Navigation {
    Files(Files),
    Library(crate::app::library_list::session::Navigation),
    #[cfg(not(feature = "simple-band-compare"))]
    Menu(MenuNavigation),
    #[cfg(not(feature = "simple-band-compare"))]
    Chapters(ChapterNavigation),
    #[cfg(not(feature = "simple-band-compare"))]
    End(EndNavigation),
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
type Kept = kept_list::Screen<Navigation>;
static OPERATIONS: Operations = Operations {
    rows: xp_reader_list_kept_rows,
    destroy: xp_reader_list_kept_destroy,
};

/// Keep the list at `slot` for the popups of the next screen, only while it is the shown screen.
pub(super) fn install(slot: *const c_void, value: Navigation) {
    unsafe {
        if current_source() != slot {
            return;
        }
        let files = matches!(value, Navigation::Files(_));
        #[cfg(not(feature = "simple-band-compare"))]
        let end = matches!(value, Navigation::End(_));
        #[cfg(feature = "simple-band-compare")]
        let end = false;
        let screen = match kept_list::copy(&OPERATIONS, slot, || value) {
            Ok(screen) => screen,
            Err(refused) => {
                // A popup above the list goes with it if the screen itself was refused. The popup
                // above an end page stays.
                if matches!(refused, Refused::Screen) && !end {
                    xp_native_source_forget(slot.cast_mut());
                }
                return forget_kept();
            }
        };
        if files {
            finish_loading();
            LOADING.store(operands(screen.source().cast()), Ordering::Relaxed);
        }
        kept::keep(Some(screen))
    }
}

/// End the visit of the shown list without a kept screen.
pub(super) unsafe fn forget_kept() {
    kept::keep::<Kept>(None)
}

unsafe fn operands(head: *const Head) -> *mut Navigation {
    kept_list::operands(head)
}

extern "C" {
    /// Take the frame, also on a failure. Without `rows` only drop it.
    fn xp_native_reader_list_finish(frame: *mut c_void, rows: *mut c_void) -> bool;
}

#[no_mangle]
unsafe extern "C" fn xp_reader_list_kept_destroy(head: *mut Head) {
    if LOADING.load(Ordering::Relaxed) == operands(head) {
        LOADING.store(ptr::null_mut(), Ordering::Relaxed);
    }
    kept::destroy::<Kept>(head)
}

#[no_mangle]
unsafe extern "C" fn xp_reader_list_kept_rows(
    head: *mut Head,
    visit: Use,
    context: *mut c_void,
    out: *mut c_void,
    _: bool,
) -> bool {
    kept_list::rows(
        head,
        visit,
        context,
        out,
        |list: &mut Navigation, receipt, rows| {
            // The popups are recorded after the deep list route has returned.
            let (ready, frame) = list.rebuild(receipt);
            let rows = if ready { rows } else { ptr::null_mut() };
            !frame.is_null() && xp_native_reader_list_finish(frame, rows)
        },
    )
}

impl Navigation {
    // The scratch of each list stays off the frame of the shared entry.
    #[inline(never)]
    unsafe fn rebuild(&mut self, receipt: &Receipt) -> (bool, *mut c_void) {
        let kind = match self {
            Self::Files(_) => displayed::FILES,
            Self::Library(_) => displayed::LIBRARY,
            #[cfg(not(feature = "simple-band-compare"))]
            Self::Menu(_) => Screen::Menu as u8,
            #[cfg(not(feature = "simple-band-compare"))]
            Self::Chapters(_) => Screen::Chapters as u8,
            #[cfg(not(feature = "simple-band-compare"))]
            Self::End(_) => Screen::End as u8,
        };
        let mut frame = ptr::null_mut();
        let mut request =
            displayed::Delivery::kept(ptr::from_ref(receipt).cast(), kind, &mut frame);
        let delivery = ptr::from_mut(&mut request).cast();
        let ready = match self {
            Self::Library(list) => list.replay(delivery),
            Self::Files(files) => crate::app::files::device::replay(files, delivery),
            #[cfg(not(feature = "simple-band-compare"))]
            Self::Menu(menu) => menu_underlay::menu_rows(menu, delivery),
            #[cfg(not(feature = "simple-band-compare"))]
            Self::Chapters(chapters) => chapters.rows(delivery).unwrap_or(false),
            #[cfg(not(feature = "simple-band-compare"))]
            Self::End(end) => end.rows(receipt.commands, delivery).unwrap_or(false),
        };
        (ready, frame)
    }
}
