#![forbid(unsafe_code)]
//! Shared section navigation. A successful draw may publish its hits only
//! if no input superseded the selection in its snapshot.
use xp_ui::{
    model::{EffectKind, Input, ListState, BACK, TOUCH_RELEASED},
    runtime::{Publication, SceneGate},
    settings::hits,
};
pub struct Navigation {
    pub state: ListState,
    pub hits: Option<hits::Layout>,
    pub gate: SceneGate,
}

#[derive(Debug, PartialEq, Eq)]
pub enum InputResult {
    Idle,
    Repaint,
    Back,
    Activate { index: u16, haptic: bool },
}

impl Default for Navigation {
    fn default() -> Self {
        Self {
            state: ListState::new(0),
            hits: None,
            gate: SceneGate::default(),
        }
    }
}

impl Navigation {
    pub fn accepts(&self, index: u16) -> bool {
        !self.gate.failed() && self.state.selected == i32::from(index)
    }
    pub fn publish(&mut self, next: &ListState, pending: i32, hits: hits::Layout) -> Publication {
        let status = self
            .gate
            .publish(self.state.navigation_revision == next.navigation_revision);
        self.hits = match status {
            Publication::Current => {
                self.state.publish(next, pending);
                Some(hits)
            }
            Publication::Stale => None,
        };
        status
    }

    pub fn reset_ui(&mut self) {
        self.hits = None;
        self.state.navigation_revision = self.state.navigation_revision.wrapping_add(1);
    }

    pub fn input(&mut self, mut input: Input, count: u16) -> InputResult {
        let admission = self.gate.input(&input);
        if admission.consume {
            return if self.gate.failed() && input.released & BACK != 0 {
                InputResult::Back
            } else if admission.retry {
                InputResult::Repaint
            } else {
                InputResult::Idle
            };
        }
        if !self.state.interest(input.now_ms).due(&input) {
            return InputResult::Idle;
        }
        if input.touch_flags != 0 {
            input.action = 0;
            if let Some(hit) = self
                .hits
                .as_ref()
                .and_then(|h| h.hit(input.touch_x, input.touch_y))
            {
                input.action = hit.action;
                input.value = hit.value;
            }
        }
        let effect = self.state.update(input, count.into(), true);
        if effect.kind == EffectKind::Cancel as u8 {
            return InputResult::Back;
        }
        if effect.kind == EffectKind::Activate as u8 {
            self.select(effect.value, count);
            return InputResult::Activate {
                index: effect.value as u16,
                haptic: input.action != 0 && input.touch_flags & TOUCH_RELEASED != 0,
            };
        }
        if effect.invalidate != 0 {
            InputResult::Repaint
        } else {
            InputResult::Idle
        }
    }

    pub fn select(&mut self, index: i32, count: u16) {
        self.state.selected = index.clamp(0, (i32::from(count) - 1).max(0));
        self.state.follow = 1;
        self.state.navigation_revision = self.state.navigation_revision.wrapping_add(1);
    }

    pub fn reject(&mut self, resident: bool) {
        if resident {
            self.gate.reject_until_input()
        } else {
            self.gate.reject()
        }
        self.reset_ui();
        self.state.active = -1;
        self.state.pending_scroll = 0;
        self.state.last_repeat = 0;
    }
}
