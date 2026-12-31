#![forbid(unsafe_code)]
use xp_ui::{
    model::{self, Input},
    reader::percent::{Outcome, State},
    scene::{Interaction, Rect},
    utility::KEYPAD,
};

#[test]
fn held_confirm_opens_without_typing_and_focus_wraps() {
    let mut state = State::new(73);
    let release = Input {
        released: model::CONFIRM,
        ..Default::default()
    };
    let press = Input {
        held: model::CONFIRM,
        held_ms: 500,
        ..Default::default()
    };
    assert_eq!(state.update(press, None, false).outcome, Outcome::Redraw);
    assert_eq!(state.update(release, None, false).outcome, Outcome::None);
    assert_eq!(state.value(), 73);
    for key in [model::SCREEN_UP, model::SCREEN_LEFT] {
        state.update(
            Input {
                pressed: key,
                ..Default::default()
            },
            None,
            false,
        );
    }
    assert_eq!(
        state.update(release, None, false).outcome,
        Outcome::Confirm(73)
    );
}
#[test]
fn keypad_replaces_then_appends_at_most_one_hundred() {
    let mut s = State::new(60);
    s.enable_touch();
    assert!(s.keypad().unwrap().focus.is_none());
    let tap = |state: &mut State, value| {
        let hit = Interaction {
            rect: Rect {
                x: 0,
                y: 0,
                w: 4,
                h: 4,
            },
            inputs: 1,
            action: KEYPAD,
            value,
            ..Default::default()
        };
        let press = Input {
            touch_x: 1,
            touch_y: 1,
            touch_flags: model::TOUCH_PRESSED,
            ..Default::default()
        };
        state.update(press, Some(&[hit]), false);
        state.update(
            Input {
                touch_flags: model::TOUCH_RELEASED,
                ..press
            },
            Some(&[hit]),
            false,
        )
    };
    for key in [1, 0, 0, 1] {
        tap(&mut s, key);
    }
    assert_eq!(s.value(), 100);
    tap(&mut s, -1);
    assert_eq!(s.value(), 10);
    tap(&mut s, 9);
    assert_eq!(tap(&mut s, -2).outcome, Outcome::Confirm(10));
}
