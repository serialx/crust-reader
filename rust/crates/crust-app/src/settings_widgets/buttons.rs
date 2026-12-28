#![forbid(unsafe_code)]
use super::navigation::{InputResult, Navigation};
use crate::settings::buttons::{Change, Choice, Edges};
use xp_ui::{
    keyboard,
    model::{Input, BACK, CONFIRM, DOWN, LEFT, RIGHT, UP},
};
// Longest built-in caption plus space for a UTF-8 ellipsis and NUL.
pub const CAPTION_BYTES: usize = 132;

pub fn input(choice: &mut Choice, nav: &mut Navigation, input: Input, front: i32) -> Change {
    let repaint = Change::Repaint { haptic: false };
    match choice {
        Choice::Layouts(s) => match nav.input(input, keyboard::LAYOUT_CODES.len() as u16) {
            InputResult::Idle => Change::Idle,
            InputResult::Back => Change::Back,
            InputResult::Repaint => repaint,
            InputResult::Activate { index, haptic } => {
                s.toggle(index as u8);
                Change::Repaint { haptic }
            }
        },
        Choice::Remap(s) => {
            let admission = nav.gate.input(&input);
            if admission.consume {
                return if nav.gate.failed() && input.pressed & DOWN != 0 {
                    Change::Back
                } else if admission.retry {
                    repaint
                } else {
                    Change::Idle
                };
            }
            // Page, navigation and power aliases must not delay the final release.
            let change = s.input(
                Edges {
                    up_released: input.released & UP != 0,
                    down_released: input.released & DOWN != 0,
                    held: input.held & (BACK | CONFIRM | LEFT | RIGHT | UP | DOWN) != 0,
                    now_ms: input.now_ms,
                },
                front,
            );
            if matches!(change, Change::Repaint { .. }) {
                nav.select(s.step.into(), 4);
            }
            change
        }
    }
}
