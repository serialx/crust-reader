// SAFETY(unsafe_code): the single app task lends the path and cycle words to the reader and sleep selector.
use super::{xp_state_record, xp_strings_assign, xp_strings_read, Bytes, Cycle, State};

impl State {
    // SAFETY: xp_state_file constructs the native path before boot loads state.
    // The app lends it only until the next synchronous mutation.
    pub(crate) fn path() -> Bytes {
        unsafe { xp_strings_read((&raw mut (*xp_state_record()).path).cast(), 0) }
    }
    pub(crate) fn set_path(path: &[u8]) {
        // SAFETY: assign copies from the borrowed slice before returning.
        let value = Bytes {
            data: path.as_ptr(),
            len: path.len(),
        };
        unsafe { xp_strings_assign((&raw mut (*xp_state_record()).path).cast(), 0, value) }
    }
    pub(crate) fn reset_count() {
        // SAFETY: the reader is the sole app task writer after setup.
        unsafe { (*xp_state_record()).load_count = 0 }
    }

    pub(crate) fn cycle(overlay: bool) -> Cycle {
        // SAFETY: the app is quiescent while selecting sleep art.
        unsafe { (*xp_state_record()).cycles[overlay as usize] }
    }
    pub(crate) fn set_cycle(overlay: bool, cycle: Cycle) {
        // SAFETY: same exclusive sleep phase as cycle().
        unsafe { (*xp_state_record()).cycles[overlay as usize] = cycle }
    }
}
