#![forbid(unsafe_code)]

use super::state::SceneGate;
use xp_ui::model::{Input, TOUCH_HELD, TOUCH_PRESSED};

impl SceneGate {
    pub(super) fn needs_input(&self) -> bool {
        self.failed || self.suppress_buttons != 0 || self.suppress_contact
    }

    pub(super) fn consume(&mut self, input: &Input) -> (bool, bool) {
        let gate = self;
        let failed = gate.failed;
        let consume = failed
            || u32::from(gate.suppress_buttons) & (input.pressed | input.released | input.held)
                != 0
            || gate.suppress_contact && (input.touch_flags != 0 || input.swipe != 0);
        let contact = input.touch_flags & (TOUCH_PRESSED | TOUCH_HELD) != 0;
        if failed {
            gate.suppress_buttons |= input.held as u16;
            gate.suppress_contact |= contact;
        }
        gate.suppress_buttons &= input.held as u16;
        if !contact {
            gate.suppress_contact = false;
        }
        (failed, consume)
    }
}
