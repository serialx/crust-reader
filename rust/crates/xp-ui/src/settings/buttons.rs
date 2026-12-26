#![allow(unsafe_code)]
//! Input for the two fixed lists under Settings. Both share section navigation,
//! but only the wizard reads physical front edges.
use super::{
    section::{InputResult, Navigation},
    state::{LayoutSelection, Remap},
};
use crate::{
    keyboard,
    model::{EffectKind, Input, BACK, CONFIRM, DOWN, LEFT, RIGHT, UP},
};

// Longest built-in caption plus space for a UTF-8 ellipsis and NUL.
pub const CAPTION_BYTES: usize = 132;

#[derive(Clone, Copy)]
pub enum Choice {
    Remap(Remap),
    Layouts(LayoutSelection),
}

#[derive(Debug, PartialEq, Eq)]
pub enum Change {
    Idle,
    Repaint { haptic: bool },
    Back,
    Assign([u8; 4]),
}

impl Choice {
    pub fn layouts(mask: u16, language: u8) -> Self {
        Self::Layouts(LayoutSelection {
            mask: keyboard::enabled(mask, language),
            ..Default::default()
        })
    }

    pub fn save_on_exit(&self, stored: u16) -> Option<u16> {
        match self {
            Self::Layouts(s) if s.edited != 0 && s.mask != stored => Some(s.mask),
            _ => None,
        }
    }

    pub fn input(&mut self, nav: &mut Navigation, mut input: Input, front: i32) -> Change {
        let repaint = Change::Repaint { haptic: false };
        match self {
            Self::Layouts(s) => match nav.input(input, keyboard::LAYOUT_CODES.len() as u16) {
                InputResult::Idle => Change::Idle,
                InputResult::Back => Change::Back,
                InputResult::Repaint => repaint,
                InputResult::Activate { index, haptic } => {
                    s.toggle(index as u8);
                    Change::Repaint { haptic }
                }
            },
            Self::Remap(s) => {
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
                input.held &= BACK | CONFIRM | LEFT | RIGHT | UP | DOWN;
                let effect = s.update(input, front);
                match effect.kind {
                    super::protocol::RESET => Change::Assign([0, 1, 2, 3]),
                    super::protocol::COMMIT => Change::Assign(s.mapping),
                    k if k == EffectKind::Cancel as u8 => Change::Back,
                    _ if effect.invalidate != 0 => {
                        nav.select(s.step.into(), 4);
                        repaint
                    }
                    _ => Change::Idle,
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_captions_fit() {
        use xp_core::i18n::{get, ids::*};
        for language in 0..=u8::MAX {
            for id in [
                STR_REMAP_PROMPT,
                STR_ALREADY_ASSIGNED,
                STR_REMAP_RESET_HINT,
                STR_REMAP_CANCEL_HINT,
            ] {
                let text = unsafe { core::ffi::CStr::from_ptr(get(language, id)) };
                assert!(text.to_bytes().len() + 4 <= CAPTION_BYTES);
            }
        }
    }
    #[test]
    fn wizard_uses_raw_edges_waits_for_release_and_allows_side_override() {
        for (side, expected) in [
            (0, Change::Assign([3, 2, 0, 1])),
            (UP, Change::Assign([0, 1, 2, 3])),
            (DOWN, Change::Back),
        ] {
            let mut c = Choice::Remap(Remap::default());
            let mut nav = Navigation::default();
            for raw in [3, 2, 0, 1] {
                assert_eq!(
                    c.input(
                        &mut nav,
                        Input {
                            pressed: BACK,
                            held: BACK,
                            ..Input::default()
                        },
                        raw
                    ),
                    Change::Repaint { haptic: false }
                );
            }
            assert_eq!(
                c.input(
                    &mut nav,
                    Input {
                        held: LEFT,
                        released: side,
                        ..Input::default()
                    },
                    -1
                ),
                Change::Idle
            );
            assert_eq!(
                c.input(
                    &mut nav,
                    Input {
                        held: crate::model::NAV_NEXT,
                        ..Input::default()
                    },
                    -1
                ),
                expected
            );
        }
    }

    #[test]
    fn rejected_wizard_only_accepts_down_cancel() {
        let mut c = Choice::Remap(Remap::default());
        let mut nav = Navigation::default();
        nav.reject(true);
        for raw in 0..4 {
            let _ = c.input(
                &mut nav,
                Input {
                    pressed: BACK,
                    ..Input::default()
                },
                raw,
            );
        }
        assert!(matches!(c, Choice::Remap(Remap { step: 0, .. })));
        assert_eq!(
            c.input(
                &mut nav,
                Input {
                    pressed: DOWN,
                    ..Input::default()
                },
                -1
            ),
            Change::Back
        );
    }

    #[test]
    fn layouts_only_save_edits_and_preserve_a_latin_layout() {
        for mask in 0..1024 {
            let c = Choice::layouts(mask, xp_core::i18n::language_from_code(b"FR"));
            assert_eq!(c.save_on_exit(mask), None);
            for index in 0..keyboard::LAYOUT_CODES.len() {
                let Choice::Layouts(mut s) = c else {
                    unreachable!()
                };
                let original = s.mask;
                s.toggle(index as u8);
                assert_ne!(s.mask & 15, 0);
                assert_eq!(
                    Choice::Layouts(s).save_on_exit(mask),
                    (s.mask != original && s.mask != mask).then_some(s.mask)
                );
                s.toggle(index as u8);
                assert_eq!(Choice::Layouts(s).save_on_exit(original), None);
            }
        }
    }
}
