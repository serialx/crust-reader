// SAFETY(unsafe_code): Mapped input, the renderer and the dictionary popup belong to C++.
use super::Owner;
use crate::app::epub::abi::{XpEpubHeap, XpEpubLeaves};
use xp_ui::dictionary::selection::Input;

extern "C" {
    #[cfg(all(feature = "display-uc8253", not(feature = "reader-strips")))]
    pub(in crate::app::epub::children) fn xp_selection_forget(storage: *const core::ffi::c_void);
    pub(in crate::app::epub::children) fn xp_selection_directory(
        storage: Owner,
        registry: *mut crate::dictionary::registry::Registry,
    ) -> *const u8;
    pub(in crate::app::epub::children) fn xp_selection_close(storage: Owner);
    pub(in crate::app::epub::children) fn xp_selection_buttons(popup: Owner, buttons: u8) -> bool;
    pub(in crate::app::epub::children) fn xp_selection_error(
        popup: Owner,
        title: *const u8,
        back: *const u8,
        confirmed: *mut bool,
    );
    fn xp_selection_held(x: &mut i32, y: &mut i32) -> bool;
    fn xp_selection_tapped(x: &mut i32, y: &mut i32) -> bool;
    fn xp_selection_pressed(x: &mut i32, y: &mut i32) -> bool;
}

pub(in crate::app::epub::children) fn touch(event: &mut Input, ignore: bool, dragging: bool) {
    // SAFETY: each mapped input call borrows only the two local coordinate outputs.
    let (x, y, held, tap, pressed) = unsafe {
        super::policy::touch(
            ignore,
            dragging,
            |x, y| xp_selection_held(x, y),
            |x, y| xp_selection_tapped(x, y),
            |x, y| xp_selection_pressed(x, y),
        )
    };
    if ignore || dragging {
        event.held = held as u8;
    } else if tap {
        event.tap = 1;
    } else {
        event.pressed = pressed as u8;
    }
    event.input.touch_x = x;
    event.input.touch_y = y;
}

pub(in crate::app::epub::children) fn low_memory(leaves: &XpEpubLeaves, count: usize) -> bool {
    let mut heap = XpEpubHeap {
        free_bytes: 0,
        largest_block: 0,
    };
    // SAFETY: the same synchronous default-heap snapshot used by clip::words.
    unsafe { (leaves.child_selection_physical.definition.heap)(&mut heap) };
    super::policy::low_memory(heap.free_bytes as usize, heap.largest_block as usize, count)
}
