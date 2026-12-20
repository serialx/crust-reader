use super::*;

#[derive(Default)]
pub(super) struct Model {
    pub state: State,
    pub gate: SceneGate,
    pub ready: bool,
    feedback: Feedback,
    pub pending: (Effect, bool),
}
impl Model {
    pub fn update(&mut self, input: Input, rows: i32, families: i32, cancel: bool) -> bool {
        let s = &mut self.state;
        if !cancel && (self.gate.failed() || !s.interest(input.now_ms).due(&input)) {
            return false;
        }
        let phase = s.phase;
        let popup = s.popup_active != 0;
        let effect = s.input(input, &self.feedback, self.ready, rows, families);
        self.ready &= phase == s.phase;
        let haptic = input.touch_flags & TOUCH_RELEASED != 0
            && self.ready
            && (popup && s.popup_active == 0
                || effect.action == Action::FontActivate as u8
                || effect.action == Action::EnterGroup as u8);
        self.pending = (effect, haptic);
        true
    }
    pub fn reject(&mut self, wait: bool) {
        if wait {
            self.gate.reject_until_input()
        } else {
            self.gate.reject()
        }
        self.ready = false;
        self.state.service(Event::SceneFailed, 0, 0);
        self.pending = Default::default();
    }
    pub fn publish(&mut self, old: &State, next: &Feedback) -> bool {
        let s = &mut self.state;
        let current =
            s.kind == old.kind && s.phase == old.phase && s.popup_active == old.popup_active;
        self.gate.publish(current);
        self.ready = current;
        if current {
            unsafe { xp_ui::updates::ffi::publish(s, old, next) }
            self.feedback = *next;
        }
        current
    }
}
