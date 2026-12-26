#![forbid(unsafe_code)]
//! Ordered effects of the frontlight sheet. Slider values persist only on exit.
use super::{
    State, CLEAN_PARENT, WRITE_BLE, WRITE_BRIGHTNESS, WRITE_LIGHT, WRITE_SETTINGS, WRITE_WARMTH,
};

#[derive(Debug, PartialEq, Eq)]
pub enum Output {
    Brightness(u8),
    Warmth(u8),
    Light(u8),
    Screen(u8, u8, u8),
    Ble(u8),
    StopBle,
    Save,
    CleanParent,
}

pub fn apply(state: &State, writes: u32, mut emit: impl FnMut(Output)) {
    if writes & WRITE_BRIGHTNESS != 0 {
        emit(Output::Brightness(state.brightness));
    }
    if writes & WRITE_WARMTH != 0 {
        emit(Output::Warmth(state.warmth));
    }
    if writes & WRITE_LIGHT != 0 {
        emit(Output::Light(state.light_on));
    }
    if writes & WRITE_SETTINGS != 0 {
        emit(Output::Screen(
            state.inverted,
            state.orientation,
            state.touch_mode,
        ));
        emit(Output::Save);
    }
    if writes & WRITE_BLE != 0 {
        emit(Output::Ble(state.ble_enabled));
        if state.ble_enabled == 0 {
            emit(Output::StopBle);
        }
        emit(Output::Save);
    }
    if writes & CLEAN_PARENT != 0 {
        emit(Output::CleanParent);
    }
}

pub fn changed(state: &State, brightness: u8, warmth: u8, on: u8) -> bool {
    brightness != state.brightness
        || warmth != state.warmth
        || (state.light_changed != 0 && on != state.light_on)
}

pub fn capacities(state: &State, warmth: bool, touch: bool) -> (u16, u16) {
    let extra =
        u16::from(state.ble_compiled != 0 && state.light_unavailable == 0 && warmth && touch);
    (43 + extra, 11 + extra)
}

#[cfg(test)]
mod tests {
    use super::{Output::*, *};
    use crate::{
        model::{Input, CONFIRM, LEFT, RIGHT, TOUCH_RELEASED},
        scene::{Interaction, Rect},
        utility::{Feedback, Screen, TILE, WARMTH_STEP},
    };

    #[test]
    fn capacities_cover_all_light_touch_and_radio_combinations() {
        for flags in 0..16 {
            let state = State {
                light_unavailable: u8::from(flags & 1 == 0),
                ble_compiled: u8::from(flags & 8 != 0),
                ..State::default()
            };
            assert_eq!(
                capacities(&state, flags & 2 != 0, flags & 4 != 0),
                if flags == 15 { (44, 12) } else { (43, 11) }
            );
        }
    }

    #[test]
    fn switch_owned_light_is_not_an_exit_write() {
        let state = State {
            light_on: 1,
            ..State::default()
        };
        assert!(!changed(&state, 0, 0, 0));
        assert!(changed(
            &State {
                light_changed: 1,
                ..state
            },
            0,
            0,
            0
        ));
        assert!(changed(&state, 0, 10, 0));
        assert!(changed(&state, 10, 0, 0));
    }

    #[test]
    fn frontlight_setter_trace() {
        let mut s = State {
            kind: Screen::Frontlight as u8,
            brightness: 60,
            warmth: 40,
            light_on: 1,
            ble_compiled: 1,
            touch_mode: 2,
            ..State::default()
        };
        assert!(s.init());
        let mut check = |input: Input, action, value, expected: &[Output]| {
            let hit = Interaction {
                rect: Rect {
                    x: 0,
                    y: 0,
                    w: 10,
                    h: 10,
                },
                inputs: 1,
                action,
                value,
                ..Interaction::default()
            };
            let effect = s.update(&input, Some(&[hit]), &Feedback::default());
            let mut index = 0;
            apply(&s, effect.writes, |output| {
                assert_eq!(output, expected[index]);
                index += 1;
            });
            assert_eq!(index, expected.len());
        };
        check(
            Input {
                released: CONFIRM,
                ..Input::default()
            },
            0,
            0,
            &[Light(0)],
        );
        check(
            Input {
                pressed: RIGHT,
                ..Input::default()
            },
            0,
            0,
            &[Brightness(61), Light(1)],
        );
        check(
            Input {
                pressed: LEFT,
                ..Input::default()
            },
            0,
            0,
            &[Brightness(60)],
        );
        let tap = Input {
            touch_flags: TOUCH_RELEASED,
            touch_x: 2,
            touch_y: 2,
            ..Input::default()
        };
        check(tap, WARMTH_STEP, 1, &[Warmth(41)]);
        check(tap, TILE, 0, &[Screen(1, 0, 2), Save]);
        check(tap, TILE, 2, &[Screen(1, 1, 2), Save]);
        check(tap, TILE, 3, &[Screen(1, 1, 0), Save]);
        check(tap, TILE, 4, &[Ble(1), Save]);
        check(tap, TILE, 4, &[Ble(0), StopBle, Save]);
        check(tap, TILE, 1, &[CleanParent]);
        assert!(changed(&s, 60, 40, 1));
    }
}
