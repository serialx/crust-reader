#![forbid(unsafe_code)]
//! When a server page ends its pump pass early, and which Back leaves it.
//!
//! The debounce needs two polls of the input to accept a press and two more for
//! the release. The driver polls once per pass, so a pass that goes on while a
//! button is down can lose the press. The driver stays the only owner of the edges.
use crate::model::{Input, BACK};

/// Time between two looks at the raw contacts. Measured with the clock,
/// because one pump step can take long during a transfer.
const LOOK_MS: u32 = 16;

/// Decides when a pass looks at the raw contacts. Start one with each pass.
pub struct Look(u32);
impl Look {
    pub fn new(now: u32) -> Self {
        Self(now)
    }
    pub fn due(&mut self, now: u32) -> bool {
        let due = now.wrapping_sub(self.0) >= LOOK_MS;
        if due {
            self.0 = now;
        }
        due
    }
}

/// Any button ends the pass, power too: its hold time decides about sleep. `contact`
/// is the raw look, `held` the accepted buttons of the current frame.
pub fn gives_way(contact: bool, held: u32) -> bool {
    contact || held != 0
}

/// A Back that was already down when the server started closed a child. Its
/// release does not leave the page, however often the page asks about that frame.
#[derive(Default)]
pub struct Inherited(bool);
impl Inherited {
    pub fn new(held: u32) -> Self {
        Self(held & BACK != 0)
    }
    pub fn leaves(&mut self, input: &Input) -> bool {
        let inherited = self.0;
        self.0 &= (input.held | input.released) & BACK != 0;
        input.released & BACK != 0 && !inherited
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{CONFIRM, POWER};

    #[test]
    fn looks_every_16_ms_across_the_clock_wrap() {
        let mut look = Look::new(u32::MAX - 7);
        assert!(!look.due(u32::MAX));
        assert!(!look.due(7));
        assert!(look.due(8));
        assert!(!look.due(23));
        assert!(look.due(500));
        assert!(!look.due(515));
    }
    #[test]
    fn every_button_ends_the_pass() {
        assert!(!gives_way(false, 0));
        assert!(gives_way(false, POWER));
        assert!(gives_way(false, BACK));
        assert!(gives_way(true, 0));
    }
    #[test]
    fn only_a_back_pressed_on_the_page_leaves_it() {
        let frame = |held, released| Input {
            held,
            released,
            ..Input::default()
        };
        let mut own = Inherited::new(CONFIRM);
        assert!(!own.leaves(&frame(BACK, CONFIRM)));
        assert!(own.leaves(&frame(0, BACK)));
        let mut child = Inherited::new(BACK);
        assert!(!child.leaves(&frame(BACK, 0)));
        assert!(!child.leaves(&frame(0, BACK)));
        assert!(!child.leaves(&frame(0, BACK))); // The same frame again.
        assert!(!child.leaves(&frame(0, 0)));
        assert!(!child.leaves(&frame(BACK, 0)));
        assert!(child.leaves(&frame(0, BACK)));
        // Another poll can take the release first. The next press counts again.
        let mut taken = Inherited::new(BACK);
        assert!(!taken.leaves(&frame(0, 0)));
        assert!(taken.leaves(&frame(0, BACK)));
    }
}
