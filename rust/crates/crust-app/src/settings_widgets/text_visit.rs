#![forbid(unsafe_code)]
//! Popup input precedes the scene gate. Check the gate again after the
//! model lock is released because a concurrent paint can reject the list.
use super::{text_due, text_input, Text};
use crate::settings::text::Action;
use xp_ui::{
    model::{Input, BACK, TOUCH_RELEASED},
    reader_chrome::hits::Layout as Hits,
    runtime::SceneGate,
};
#[derive(Default)]
pub struct Model {
    pub state: Text,
    pub hits: Hits,
    pub ready: bool,
    pub gate: SceneGate,
}

pub trait Visit {
    fn with_model<R>(&self, f: impl FnOnce(&mut Model) -> R) -> R;
    fn repaint(&self);
    fn haptic(&self);
    fn activate(&self, row: i32);

    fn input(&self, mut input: Input, consumed: bool, changed: bool) -> bool {
        if changed {
            self.repaint();
        }
        if consumed {
            return false;
        }
        let mut retry = false;
        let mut cancel = false;
        let effect = self.with_model(|m| {
            if m.gate.needs_input() {
                let admission = m.gate.input(&input);
                retry = admission.retry;
                cancel = m.gate.failed() && input.released & BACK != 0;
                if admission.consume || m.gate.failed() {
                    return None;
                }
            }
            if !text_due(&m.state, &input) {
                return None;
            }
            if m.ready && m.hits.generation == u32::from(m.state.tab) + 1 && input.touch_flags != 0
            {
                if let Some(hit) = m.hits.hit(input.touch_x, input.touch_y) {
                    input.action = hit.action;
                    input.value = hit.value;
                }
            }
            Some(text_input(&mut m.state, &input))
        });
        if retry {
            self.repaint();
        }
        let Some(effect) = effect else { return cancel };
        if self.with_model(|m| m.gate.failed()) {
            self.repaint();
            return false;
        }
        if effect.redraw() {
            self.repaint();
        }
        let activate = matches!(effect, Action::Open { .. });
        if input.action != 0
            && input.touch_flags & TOUCH_RELEASED != 0
            && (activate || effect.redraw() || input.action == 2)
        {
            self.haptic();
        }
        if let Action::Open { row, .. } = effect {
            self.activate(row);
        }
        effect == Action::Back
    }
}
