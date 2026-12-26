// SAFETY(unsafe_code): the old hint loop supplies live page and band pointers during the host comparison.
use super::*;
/// Frozen hint painter used by the host differential test.
#[export_name = "xp_viewer_page_image"]
pub(crate) unsafe extern "C" fn image(page: *const c_void, target: &GlyphTarget, pass: u8) {
    (*page.cast::<Page>()).image(target, pass)
}
/// Null: no memory.
#[export_name = "xp_viewer_page_edge"]
pub(crate) unsafe extern "C" fn edge(page: Raw, pass: u8) -> *mut u8 {
    (*page.cast::<Page>())
        .edge(pass)
        .map_or(ptr::null_mut(), NonNull::as_ptr)
}
