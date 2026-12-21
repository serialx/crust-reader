// Compile the device-only retry branch with a persistent index shortage.
use core::cell::Cell;
extern "C" {
    fn xp_native_restore_navigation() -> bool;
    fn trace(c: u8);
}

struct Session {
    leaves: Leaves,
    resources: Resources,
    waiting: Cell<bool>,
}
struct Resources {
    font_owner: (),
}
struct Leaves;
impl Leaves {
    unsafe fn font_release(&self, _: ()) {
        trace(b'F');
    }
}
struct State {
    ready: bool,
}
impl Session {
    fn entry_resources(&self) {}
    fn load_book(&self, _: &(), show: bool, indexing: bool) -> bool {
        unsafe {
            trace(match (show, indexing) {
                (true, false) => b'A',
                (false, true) => b'R',
                _ => b'!',
            })
        };
        self.waiting.set(true);
        false
    }
    fn waiting_for_index_memory(&self) -> bool {
        self.waiting.get()
    }
    fn model(&self, update: impl FnOnce(&mut State)) {
        let mut state = State { ready: true };
        update(&mut state);
        unsafe { trace(if state.ready { b'!' } else { b'X' }) };
    }
}

mod lifetime {
    use super::*;
    include!("entry.rs");
}

#[no_mangle]
pub extern "C" fn failed_retry() -> bool {
    Session {
        leaves: Leaves,
        resources: Resources { font_owner: () },
        waiting: Cell::new(false),
    }
    .entry_load_book()
}
