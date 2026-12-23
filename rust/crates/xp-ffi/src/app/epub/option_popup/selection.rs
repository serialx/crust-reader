//! A selection error is a titled dialog over the last complete page.
//! The dictionary publication captures the page and puts the dialog over it.
use super::*;
use xp_ui::scene::Refresh;

#[inline(never)]
pub(in crate::app::epub) unsafe fn present(
    resources: &Resources,
    popup: *mut c_void,
    _slot: [*const c_void; 2],
) {
    #[cfg(all(feature = "display-uc8253", not(feature = "reader-strips")))]
    {
        let selected = (XP_EPUB_OPTIONS.rows.selection)(popup);
        if crate::app::epub::children::lookup_bands::submit(_slot[0], _slot[1], popup, selected) {
            return;
        }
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
                title: true,
            },
            &XP_EPUB_OPTIONS,
        );
        (resources.refresh)(Refresh::Fast as u8);
    }
}

/// Touch input may use the dialog as soon as its pixels are certain.
pub(in crate::app::epub) unsafe fn publish(popup: *mut c_void) {
    (XP_EPUB_OPTIONS.publish)(popup)
}
