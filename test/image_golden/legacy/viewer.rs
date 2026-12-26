// SAFETY(unsafe_code): the old hint loop supplies live page and band pointers during the host comparison.
use super::*;
/// Null: no memory.
#[export_name = "xp_viewer_page_edge"]
pub(crate) unsafe extern "C" fn edge(page: Raw, pass: u8) -> *mut u8 {
    (*page.cast::<Page>())
        .edge(pass)
        .map_or(ptr::null_mut(), NonNull::as_ptr)
}
