// SAFETY(unsafe_code): Only the C++ comparison fixtures call this adapter. The scene
// borrows their command array and they keep the row callbacks alive through paint.
use xp_ui::{
    ffi::{Buffer, SceneView},
    model::ListState,
    scene::Error,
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
    let (Some(state), Some(l), Some(s), Some(b)) = (
        unsafe { state.as_ref() },
        unsafe { layout.as_ref() },
        unsafe { rows.as_ref() },
        unsafe { storage.as_ref() },
    ) else {
        return 0;
    };
    if next.is_null()
        || scene.is_null()
        || hits.is_null()
        || b.commands.is_null()
        || b.command_capacity > 256
        || b.hit_capacity != 0
        || s.row.is_none()
        || s.width.is_none()
        || s.height.is_none()
        || s.line.is_none()
    {
        return 0;
    }
    let mut services = unsafe { s.borrow(None) };
    let commands =
        unsafe { core::slice::from_raw_parts_mut(b.commands, usize::from(b.command_capacity)) };
    let mut next_state = *state;
    let mut routing = hits::Layout::default();
    let prepared = match settings_ffi::view(
        state,
        l,
        &mut services,
        s.count,
        commands,
        &mut next_state,
        &mut routing,
    ) {
        Ok(prepared) => prepared,
        Err(Error::Capacity) => return 2,
        Err(_) => return 0,
    };
    unsafe {
        next.write(next_state);
        hits.write(routing);
        scene.write(prepared.scene(b.commands));
    }
    1
}
