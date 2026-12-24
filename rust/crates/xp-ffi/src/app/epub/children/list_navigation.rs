//! Navigation owns the last row source until it is released by the renderer.
//! Files uses bands in the diagnostic build as well as the release build.
use super::displayed::{self, Rebuild};
#[cfg(not(feature = "simple-band-compare"))]
use super::{
    end::EndNavigation,
    menu_underlay::{self, ChapterNavigation, MenuNavigation},
};
use crate::app::{
    epub::{
        children::list::HeaderSample,
        option_popup::{current_source, layer as options},
    },
    scene::{
        kept::{self, Head, Operations},
        kept_list,
        list::{layered, layers, target, xp_native_source_forget, Use},
    },
};
use core::{cell::UnsafeCell, ffi::c_void, ptr, sync::atomic::Ordering};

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
/// A list that stays on the panel while the next screen opens. Its option popups outlive
/// their widgets as copies.
struct Kept {
    picture: layers::Kept<options::Copy>,
    status: Option<HeaderSample>,
    orientation: u8,
    list: UnsafeCell<Navigation>,
}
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
        let (receipt, status) = displayed::picture(slot);
        let Ok(picture) = layered::keep(receipt) else {
            return forget_kept();
        };
        let orientation = target().glyphs.orientation;
        let Some(screen) = kept::Kept::allocate(&OPERATIONS, || Kept {
            picture,
            status,
            orientation,
            list: UnsafeCell::new(value),
        }) else {
            // A popup above the list goes with it. The popup above an end page stays.
            if !end {
                xp_native_source_forget(slot.cast_mut());
            }
            return forget_kept();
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
    kept::value::<Kept>(head.cast_mut()).list.get()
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
    let screen = kept::value::<Kept>(head);
    let receipt = &screen.picture.receipt;
    kept_list::lend_recorded(screen.orientation, visit, context, out, &mut |rows| {
        // The popups are recorded after the deep list route has returned.
        (*screen.list.get())
            .rebuild(receipt, screen.status)
            .is_some_and(|again| again.give(receipt, false, rows).is_ok())
    })
}

impl Navigation {
    // The scratch of each list stays off the frame of the shared entry.
    #[inline(never)]
    unsafe fn rebuild(
        &mut self,
        receipt: &layers::Receipt,
        status: Option<HeaderSample>,
    ) -> Option<layered::Again> {
        let mut request = Rebuild {
            receipt,
            status,
            again: None,
        };
        let delivery = &mut request;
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
        request.again.filter(|_| ready)
    }
}
