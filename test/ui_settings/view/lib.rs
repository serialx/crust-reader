// SAFETY(unsafe_code): Only the C++ comparison fixtures call this adapter. The scene
// borrows their command array and they keep the row callbacks alive through paint.
use xp_ui::{
    ffi::{Buffer, SceneView},
    model::ListState,
    settings::{
        hits,
        settings_ffi::{self, Services},
        view::Layout,
    },
};

/// # Safety
/// The descriptors must obey the shared list kit's view contract. The three
/// outputs and command array are exclusive and disjoint from all inputs.
#[no_mangle]
pub unsafe extern "C" fn fixture_list_view(
    state: *const ListState,
    layout: *const Layout,
    rows: *const Services,
    storage: *const Buffer,
    next: *mut ListState,
    scene: *mut SceneView,
    hits: *mut hits::Layout,
) -> u8 {
    // SAFETY: The caller supplies the same descriptors with the same lifetimes.
    unsafe { settings_ffi::view(state, layout, rows, storage, next, scene, hits) }
}
