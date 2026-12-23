//! A selection error is a titled dialog over the last complete page.
//! Dictionary capture already prepares the frozen dialog and its labels.
use super::*;
use xp_ui::scene::Refresh;

#[inline(never)]
pub(in crate::app::epub) unsafe fn present(
    resources: &Resources,
    popup: *mut c_void,
    _slot: *const c_void,
) {
    #[cfg(all(feature = "display-uc8253", not(feature = "reader-strips")))]
    if !_slot.is_null() && super::rows::submit(_slot, popup) {
        return;
    }
    // Resident refusal leaves the previous picture intact.
    if !cfg!(feature = "band-only") {
        hints(resources);
        compose(
            resources,
            &Source {
                live: popup,
                saved: core::ptr::null(),
                selection: LIVE_TITLE,
            },
            &XP_EPUB_OPTIONS,
        );
        (resources.refresh)(Refresh::Fast as u8);
    }
}
