#![allow(unsafe_code)]
extern crate std;
use super::*;
use crate::{model::*, scene::Interaction};
use std::{format, string::String};

struct UtilityTestResources {
    description: bool,
}

impl Texts for UtilityTestResources {
    fn present(&self, handle: u32) -> Result<bool, crate::scene::Error> {
        Ok(match handle {
            DESCRIPTION => self.description,
            TITLE | ACTION_LABEL | MORE_LABEL => true,
            _ => false,
        })
    }

    fn height(&self, _: u32, _: i32, _: i16, _: u8, _: u8) -> Result<i16, crate::scene::Error> {
        Ok(20)
    }
}

impl Metrics for UtilityTestResources {
    fn width(&mut self, _: i32, _: &[u8], _: u8) -> i32 {
        20
    }
    fn line_height(&mut self, _: i32) -> i32 {
        20
    }
}

fn utility_test_layout() -> Layout {
    let screen = crate::scene::Rect {
        x: 0,
        y: 0,
        w: 480,
        h: 800,
    };
    Layout {
        screen,
        safe: screen,
        touch: 1,
        control_radius: 12,
        ..Layout::default()
    }
}

#[test]
fn utility_layout_uses_oriented_insets_before_hint_reservation() {
    use crate::scene::Rect;
    for (width, height, [top, right, bottom, left], (x, y, w, h)) in [
        (480, 800, [1, 2, 3, 4], (4, 1, 474, 796)),
        (800, 480, [4, 1, 2, 3], (3, 4, 796, 474)),
        (480, 800, [3, 4, 1, 2], (2, 3, 474, 796)),
        (800, 480, [2, 3, 4, 1], (1, 2, 796, 474)),
    ] {
        for hints_height in [0, 40] {
            let facts = Facts {
                width,
                height,
                top,
                right,
                bottom,
                left,
                metrics: Layout {
                    hints_height,
                    ..Default::default()
                },
                ..Default::default()
            };
            for (line, row, touch, small) in [(0, 44, 44, 4), (20, 48, 44, 4), (36, 80, 50, 6)] {
                let l = facts.compose(line);
                assert_eq!(l.safe, Rect { x, y, w, h });
                assert_eq!(l.hints_height, hints_height);
                assert_eq!((l.row_height, l.min_touch, l.space_sm), (row, touch, small));
                assert_eq!((l.space_md, l.space_lg), (8, 16));
            }
        }
    }
}

#[test]
fn details_offers_more_only_when_description_has_content() {
    use crate::scene::{Arena, Command, Refresh};
    let layout = utility_test_layout();
    let state = State {
        kind: Screen::Details as u8,
        ..State::default()
    };
    let mut commands = [Command::default(); 23];
    let mut hits = [Interaction::default(); 2];
    let mut metrics = UtilityTestResources { description: false };
    for description in [true, false] {
        let mut arena = Arena::new(&mut commands, &mut [], &mut hits).unwrap();
        view(
            &mut arena,
            &state,
            &layout,
            &mut metrics,
            &UtilityTestResources { description },
            Feedback::default(),
        )
        .unwrap();
        let scene = arena.finish(Refresh::Fast, 1).unwrap();
        assert!(scene.interactions.iter().any(|h| h.action == PRIMARY));
        assert_eq!(
            scene.interactions.iter().any(|h| h.action == MORE),
            description
        );
    }
}

#[test]
fn lightless_control_center_shows_and_toggles_bluetooth_when_compiled() {
    use crate::scene::{Arena, Command, Kind, Refresh};
    let layout = utility_test_layout();
    let mut commands = [Command::default(); 43];
    let mut hits = [Interaction::default(); 11];
    let resources = UtilityTestResources { description: false };
    let mut metrics = UtilityTestResources { description: false };
    for compiled in [0, 1] {
        let mut state = State {
            kind: Screen::Frontlight as u8,
            light_unavailable: 1,
            ble_compiled: compiled,
            ..State::default()
        };
        for enabled in [0, 1] {
            state.ble_enabled = enabled;
            let mut arena = Arena::new(&mut commands, &mut [], &mut hits).unwrap();
            let (feedback, _) = frontlight_view(
                &mut arena,
                &state,
                &layout,
                &mut metrics,
                &resources,
                Feedback::default(),
            )
            .unwrap();
            let scene = arena.finish(Refresh::Fast, 1).unwrap();
            assert_eq!(scene.interactions.len(), 4 + compiled as usize);
            let expected_icon = if enabled != 0 {
                BLUETOOTH
            } else {
                BLUETOOTH_OFF
            };
            assert_eq!(
                scene
                    .commands
                    .iter()
                    .any(|c| c.kind == Kind::Bitmap as u8 && c.resource == expected_icon),
                compiled != 0
            );
            assert_eq!(
                state
                    .update(
                        &Input {
                            released: crate::model::CONFIRM,
                            ..Input::default()
                        },
                        Some(scene.interactions),
                        &feedback
                    )
                    .writes,
                0
            );
            if let Some(tile) = scene
                .interactions
                .iter()
                .find(|h| h.action == TILE && h.value == 4)
            {
                let effect = state.update(
                    &Input {
                        touch_flags: TOUCH_RELEASED,
                        touch_x: tile.rect.x + 1,
                        touch_y: tile.rect.y + 1,
                        ..Input::default()
                    },
                    Some(scene.interactions),
                    &feedback,
                );
                assert_eq!(effect.writes, WRITE_BLE);
                assert_eq!(state.ble_enabled, 1 - enabled);
            }
        }
    }
}

#[test]
fn two_sliders_and_five_tiles_fit_the_full_control_center_budget() {
    use crate::scene::{Arena, Command, Refresh};
    let layout = Layout {
        light_present: 1,
        has_warmth: 1,
        ..utility_test_layout()
    };
    let state = State {
        kind: Screen::Frontlight as u8,
        ble_compiled: 1,
        brightness: 60,
        warmth: 50,
        ..State::default()
    };
    let mut commands = [Command::default(); 44];
    let mut hits = [Interaction::default(); 12];
    let mut metrics = UtilityTestResources { description: false };
    let texts = UtilityTestResources { description: false };
    let mut arena = Arena::new(&mut commands, &mut [], &mut hits).unwrap();
    frontlight_view(
        &mut arena,
        &state,
        &layout,
        &mut metrics,
        &texts,
        Feedback::default(),
    )
    .unwrap();
    let scene = arena.finish(Refresh::Fast, 1).unwrap();
    assert_eq!(scene.commands.len(), 44);
    assert_eq!(scene.interactions.len(), 12);
}

#[test]
fn slide_owned_tiles_show_state_without_accepting_taps() {
    use crate::scene::{Arena, Command, Kind, Refresh};
    let layout = Layout {
        switch_owns_night: 1,
        switch_owns_touch: 1,
        ..utility_test_layout()
    };
    let state = State {
        kind: Screen::Frontlight as u8,
        inverted: 1,
        touch_mode: 1,
        ..State::default()
    };
    let mut commands = [Command::default(); 43];
    let mut hits = [Interaction::default(); 11];
    let mut arena = Arena::new(&mut commands, &mut [], &mut hits).unwrap();
    let resources = UtilityTestResources { description: false };
    let mut metrics = UtilityTestResources { description: false };
    frontlight_view(
        &mut arena,
        &state,
        &layout,
        &mut metrics,
        &resources,
        Feedback::default(),
    )
    .unwrap();
    let scene = arena.finish(Refresh::Fast, 1).unwrap();
    for (resource, value) in [(MOON, 0), (TOUCH_ICON, 3)] {
        assert!(scene
            .commands
            .iter()
            .any(|c| c.kind == Kind::Bitmap as u8 && c.resource == resource && c.paint == 1));
        assert!(!scene
            .interactions
            .iter()
            .any(|h| h.action == TILE && h.value == value));
    }
}
#[test]
fn frozen_application_traces() {
    let mut actual = String::new();
    for edge in [false, true] {
        for button in 0..8 {
            let mut s = State {
                kind: Screen::Interval as u8,
                value: 20,
                maximum: 100,
                small_step: 1,
                large_step: 10,
                edge_buttons: u8::from(edge),
                ..State::default()
            };
            assert!(s.init());
            let (mut paints, mut done, mut result) = (0, 0, 0);
            for phase in 0..6 {
                let i = Input {
                    pressed: if phase == 0 { 1 << button } else { 0 },
                    released: if phase == 5 { 1 << button } else { 0 },
                    held: if phase < 5 { 1 << button } else { 0 },
                    held_ms: phase * 250,
                    now_ms: 1000 + phase * 250,
                    ..Input::default()
                };
                let e = s.update(&i, None, &Feedback::default());
                paints += i32::from(e.navigation.invalidate);
                if e.navigation.kind != 0 {
                    done += 1;
                    result = if e.navigation.kind == 1 {
                        -1
                    } else {
                        e.navigation.value
                    }
                };
                actual += &format!(
                    "interval {} {} {} {} {} {} {}\n",
                    u8::from(edge),
                    button,
                    phase,
                    s.value,
                    paints,
                    done,
                    result
                );
            }
        }
    }
    for own in [false, true] {
        for start in [1, 60, 100] {
            for button in [0, 1, 4, 5] {
                let mut s = State {
                    kind: Screen::Frontlight as u8,
                    brightness: start,
                    switch_owns_light: u8::from(own),
                    ..State::default()
                };
                assert!(s.init());
                let (mut paints, mut done, mut bw, mut ow) = (0, 0, 0, 0);
                for phase in 0..6 {
                    let i = Input {
                        pressed: if phase == 0 { 1 << button } else { 0 },
                        released: if phase == 5 { 1 << button } else { 0 },
                        held: if phase < 5 { 1 << button } else { 0 },
                        held_ms: phase * 250,
                        now_ms: 1000 + phase * 250,
                        ..Input::default()
                    };
                    let e = s.update(&i, None, &Feedback::default());
                    paints += i32::from(e.navigation.invalidate);
                    done += i32::from(e.navigation.kind != 0);
                    bw += i32::from(e.writes & WRITE_BRIGHTNESS != 0);
                    ow += i32::from(e.writes & WRITE_LIGHT != 0);
                    actual += &format!(
                        "light {} {} {} {} {} {} {} {} {} {} {}\n",
                        u8::from(own),
                        start,
                        button,
                        phase,
                        s.brightness,
                        s.light_on,
                        s.light_changed,
                        paints,
                        done,
                        bw,
                        ow
                    );
                }
            }
        }
    }
    for tile in 0..4 {
        let mut s = State {
            kind: Screen::Frontlight as u8,
            orientation: 3,
            touch_mode: 2,
            touch_restore: 2,
            ..State::default()
        };
        let (mut paints, mut done, mut saves, mut promoted) = (0, 0, 0, 0);
        let hits = [Interaction {
            rect: crate::scene::Rect {
                x: 0,
                y: 0,
                w: 100,
                h: 100,
            },
            action: TILE,
            value: tile,
            inputs: 1,
            ..Interaction::default()
        }];
        for n in 0..2 {
            let e = s.update(
                &Input {
                    touch_flags: TOUCH_RELEASED,
                    touch_x: 10,
                    touch_y: 10,
                    ..Input::default()
                },
                Some(&hits),
                &Feedback::default(),
            );
            paints += i32::from(e.navigation.invalidate);
            done += i32::from(e.navigation.kind != 0);
            saves += i32::from(e.writes & WRITE_SETTINGS != 0);
            promoted += i32::from(e.writes & CLEAN_PARENT != 0);
            actual += &format!(
                "tile {} {} {} {} {} {} {} {} {} {} {}\n",
                tile,
                n,
                s.inverted,
                s.orientation,
                s.touch_mode,
                s.touch_restore,
                saves,
                u8::from(s.clean_revision != 0),
                promoted,
                done,
                paints
            );
        }
    }
    for dragged in [false, true] {
        for kind in 0..3 {
            let mut s = State {
                kind: Screen::Frontlight as u8,
                dragging: u8::from(dragged),
                ..State::default()
            };
            let e = s.update(
                &Input {
                    touch_flags: TOUCH_RELEASED,
                    touch_x: 20,
                    touch_y: if kind == 0 { 400 } else { 20 },
                    swipe: if kind == 1 { SWIPE_UP } else { 0 },
                    ..Input::default()
                },
                Some(&[]),
                &Feedback {
                    panel_bottom: 300,
                    ..Feedback::default()
                },
            );
            actual += &format!(
                "dismiss {} {} {} {} {} {}\n",
                u8::from(dragged),
                kind,
                u8::from(e.navigation.kind != 0),
                s.dragging,
                u8::from(s.clean_revision != 0),
                e.navigation.invalidate
            );
        }
    }
    let expected = include_str!("../../../../../test/ui_utility/input.golden");
    assert_eq!(actual, expected);
}
#[test]
fn settings_sleep_interval_requires_the_underlying_list() {
    use crate::scene::{Arena, Command, Kind};

    // SettingsActivity::openSleepTimeoutPicker launches a non-reader dialog.
    // recordDialog classifies it by the first command.
    for touch in [0, 1] {
        let mut state = State {
            kind: Screen::Interval as u8,
            minimum: 1,
            maximum: 31,
            small_step: 1,
            large_step: 5,
            value: 15,
            ..State::default()
        };
        assert!(state.init());
        let mut commands = [Command::default(); 64];
        let mut hits = [Interaction::default(); 16];
        let mut arena = Arena::new(&mut commands, &mut [], &mut hits).unwrap();
        let (_, refresh) = view(
            &mut arena,
            &state,
            &Layout {
                touch,
                ..utility_test_layout()
            },
            &mut UtilityTestResources { description: false },
            &UtilityTestResources { description: false },
            Feedback::default(),
        )
        .unwrap();
        let scene = arena.finish(refresh, 1).unwrap();
        assert_ne!(scene.commands[0].kind, Kind::Clear as u8);
    }
}

#[test]
fn contact_grab_and_release_keeps_last_held_x() {
    let mut s = State {
        kind: Screen::Interval as u8,
        maximum: 100,
        ..State::default()
    };
    assert!(s.init());
    let hits = [Interaction {
        rect: crate::scene::Rect {
            x: 10,
            y: 10,
            w: 100,
            h: 40,
        },
        action: SLIDER,
        inputs: 1 | DRAG,
        ..Interaction::default()
    }];
    for (flags, x, expected) in [
        (TOUCH_PRESSED | TOUCH_HELD, 20, 10),
        (TOUCH_HELD, 150, 100),
        (TOUCH_RELEASED, -1, 100),
    ] {
        s.update(
            &Input {
                touch_flags: flags,
                touch_x: x,
                touch_y: 20,
                ..Input::default()
            },
            Some(&hits),
            &Feedback::default(),
        );
        assert_eq!(s.value, expected);
    }
    assert_eq!(s.contact_held, 0);
    assert_eq!(s.last_drag_x, -1);
    s.update(&Input::default(), Some(&hits), &Feedback::default());
    assert_eq!(s.dragging, 0);
}
#[test]
fn layout_wire_contract() {
    use core::mem::{align_of, offset_of, size_of};
    assert_eq!(
        (
            size_of::<State>(),
            align_of::<State>(),
            offset_of!(State, kind),
            offset_of!(State, last_drag_x)
        ),
        (60, 4, 36, 52)
    );
    assert_eq!(offset_of!(State, light_unavailable), 56);
    assert_eq!(offset_of!(State, ble_compiled), 57);
    assert_eq!(offset_of!(State, ble_enabled), 58);
    assert_eq!(
        (
            size_of::<Update>(),
            align_of::<Update>(),
            offset_of!(Update, writes)
        ),
        (12, 4, 8)
    );
    assert_eq!(
        (
            size_of::<Layout>(),
            align_of::<Layout>(),
            offset_of!(Layout, popup_radius)
        ),
        (80, 4, 62)
    );
    assert_eq!(offset_of!(Layout, switch_owns_night), 75);
    assert_eq!(offset_of!(Layout, switch_owns_touch), 76);
    assert_eq!(size_of::<Facts>(), 96);
    assert_eq!(offset_of!(Facts, edge_buttons), 92);
    assert_eq!(
        (
            size_of::<Feedback>(),
            align_of::<Feedback>(),
            offset_of!(Feedback, clean_revision)
        ),
        (24, 4, 20)
    );
    assert_eq!(
        size_of::<super::ffi::TextServices>(),
        3 * size_of::<usize>()
    );
    assert_eq!(align_of::<super::ffi::TextServices>(), align_of::<usize>());
    assert_eq!(
        offset_of!(super::ffi::TextServices, text_height),
        2 * size_of::<usize>()
    );
}
#[test]
fn failed_ffi_view_never_publishes() {
    use super::ffi::{xp_ui_utility_frontlight_view, xp_ui_utility_view, TextServices};
    use crate::{
        ffi::{Buffer, Metrics, SceneView},
        scene::{Command, Rect},
    };
    use core::ptr;
    unsafe extern "C" fn text(_: *mut core::ffi::c_void, _: u32) -> *const core::ffi::c_char {
        c"Title".as_ptr()
    }
    unsafe extern "C" fn unknown(_: *mut core::ffi::c_void, _: u32) -> *const core::ffi::c_char {
        ptr::null()
    }
    unsafe extern "C" fn height(
        _: *mut core::ffi::c_void,
        _: u32,
        _: i32,
        _: i16,
        _: u8,
        _: u8,
    ) -> i16 {
        24
    }
    unsafe extern "C" fn width(
        _: *mut core::ffi::c_void,
        _: i32,
        _: *const u8,
        _: u16,
        _: u8,
    ) -> i32 {
        40
    }
    unsafe extern "C" fn line(_: *mut core::ffi::c_void, _: i32) -> i32 {
        24
    }
    let mut commands = [Command::default(); 40];
    let mut hits = [Interaction::default(); 8];
    let metrics = Metrics {
        context: ptr::null_mut(),
        width: Some(width),
        line_height: Some(line),
    };
    let mut texts = TextServices {
        context: ptr::null_mut(),
        text: Some(text),
        text_height: Some(height),
    };
    let facts = Facts {
        width: 480,
        height: 800,
        metrics: Layout {
            popup_padding: 16,
            ..Layout::default()
        },
        ..Default::default()
    };
    let mut state = State::default();
    let mut buffer = Buffer {
        commands: commands.as_mut_ptr(),
        hits: hits.as_mut_ptr(),
        command_capacity: 40,
        hit_capacity: 8,
    };
    for case in 0..7 {
        state.kind = match case {
            0 => 255,
            5 => Screen::Frontlight as u8,
            _ => 0,
        };
        let view = if case == 6 {
            xp_ui_utility_frontlight_view
        } else {
            xp_ui_utility_view
        };
        texts.text = if case == 1 {
            None
        } else if case == 2 {
            Some(unknown)
        } else {
            Some(text)
        };
        texts.text_height = if case == 3 { None } else { Some(height) };
        buffer.command_capacity = if case == 4 { 1 } else { 40 };
        let mut feedback = Feedback {
            panel_bottom: 123,
            ..Feedback::default()
        };
        let mut out = SceneView {
            commands: ptr::null(),
            text: ptr::null(),
            interactions: ptr::null(),
            generation: 777,
            command_count: 0,
            text_len: 0,
            interaction_count: 0,
            refresh: 0,
            reserved: 0,
        };
        assert_eq!(
            unsafe {
                view(
                    &state,
                    &facts,
                    &metrics,
                    &texts,
                    &buffer,
                    &mut feedback,
                    &mut out,
                )
            },
            0
        );
        assert_eq!(out.generation, 777);
        assert_eq!(feedback.panel_bottom, 123);
    }
}
#[test]
fn confirmation_defers_dismissal_and_ignores_unpublished_touch() {
    let mut state = State::default();
    assert!(state.init());
    let f = Feedback::default();
    let touch = Input {
        touch_flags: TOUCH_RELEASED,
        touch_x: 100,
        touch_y: 100,
        ..Input::default()
    };
    assert_eq!(state.update(&touch, None, &f).navigation.kind, 0);
    assert_eq!(state.dismissed, 0);
    assert_eq!(
        state
            .update(
                &Input {
                    released: BACK,
                    ..Input::default()
                },
                None,
                &f
            )
            .navigation
            .kind,
        0
    );
    assert_eq!(state.dismissed, 1);
    assert!(state.interest(10).due(&Input {
        now_ms: 10,
        ..Input::default()
    }));
    assert_eq!(state.update(&Input::default(), None, &f).navigation.kind, 1);
}
#[test]
fn publication_preserves_new_touch_feedback() {
    let mut s = State {
        kind: Screen::Interval as u8,
        maximum: 100,
        small_step: 1,
        ..State::default()
    };
    assert!(s.init());
    let hits = [Interaction {
        rect: crate::scene::Rect {
            x: 0,
            y: 0,
            w: 100,
            h: 100,
        },
        action: STEP,
        value: 1,
        inputs: 1,
        ..Interaction::default()
    }];
    let i = Input {
        touch_flags: TOUCH_RELEASED,
        touch_x: 10,
        touch_y: 10,
        ..Input::default()
    };
    s.update(&i, Some(&hits), &Feedback::default());
    let rendered = s;
    s.update(&i, Some(&hits), &Feedback::default());
    s.publish(&rendered);
    assert!(s.flashing(STEP, 1));
    assert_eq!(s.value, 2);
    let current = s;
    s.update(
        &Input {
            touch_flags: TOUCH_PRESSED,
            ..i
        },
        Some(&hits),
        &Feedback::default(),
    );
    assert!(s.flashing(STEP, 1));
    assert_eq!(s.active_action, STEP);
    s.publish(&current);
    assert_eq!(s.flash_pending, 0);
    assert_eq!(s.active_action, STEP);
}

#[test]
fn orientation_preview_tracks_live_panel_rotation() {
    use crate::scene::{Arena, Command, Refresh};
    let mut metrics = UtilityTestResources { description: false };
    for screen in 0..4 {
        for selected in 0..4 {
            let layout = Layout {
                screen_orientation: screen,
                ..utility_test_layout()
            };
            let state = State {
                kind: Screen::Frontlight as u8,
                light_unavailable: 1,
                orientation: selected,
                ..Default::default()
            };
            let mut commands = [Command::default(); 43];
            let mut hits = [Interaction::default(); 11];
            let mut arena = Arena::new(&mut commands, &mut [], &mut hits).unwrap();
            frontlight_view(
                &mut arena,
                &state,
                &layout,
                &mut metrics,
                &UtilityTestResources { description: false },
                Feedback::default(),
            )
            .unwrap();
            let scene = arena.finish(Refresh::Fast, 1).unwrap();
            let i = scene
                .commands
                .iter()
                .position(|c| c.resource == ORIENTATION_ICON)
                .unwrap();
            let icon = scene.commands[i];
            let line = scene.commands[i + 1].rect;
            let preview = usize::from((selected + 4 - screen) % 4);
            assert_eq!(icon.style, [0, 3, 2, 1][preview]);
            assert_eq!(
                (line.x - icon.rect.x, line.y - icon.rect.y, line.w, line.h),
                [(4, 29, 24, 3), (29, 4, 3, 24), (4, 0, 24, 3), (0, 4, 3, 24)][preview]
            );
        }
    }
}

mod number_format {
    use super::super::owner::format_number;
    use super::std;
    use core::ffi::{c_char, c_int, CStr};
    use xp_core::i18n::{self, ids::STR_SLEEP_TIMER_VALUE_FORMAT};

    extern "C" {
        fn snprintf(out: *mut c_char, size: usize, format: *const c_char, ...) -> c_int;
    }
    fn formatted(format: &[u8], value: i32, size: usize) -> std::vec::Vec<u8> {
        let mut out = std::vec![0xa5; size];
        format_number(&mut out, format, value);
        out
    }

    #[test]
    fn every_translated_value_format_matches_the_c_formatter() {
        for language in 0..=u8::MAX {
            let format =
                unsafe { CStr::from_ptr(i18n::get(language, STR_SLEEP_TIMER_VALUE_FORMAT)) };
            let bytes = format.to_bytes();
            let mut conversions = bytes.split(|byte| *byte == b'%').skip(1);
            assert!(
                conversions.all(|tail| tail.first() == Some(&b'u')),
                "language {language} uses a conversion other than %u: {format:?}"
            );
            for value in [0, 1, 7, 60, 255, i32::MAX, -1, i32::MIN] {
                for size in [1, 2, 5, 24, 64] {
                    let mut expected = std::vec![0xa5u8; size];
                    unsafe {
                        snprintf(
                            expected.as_mut_ptr().cast(),
                            size,
                            format.as_ptr(),
                            value as u32,
                        )
                    };
                    assert_eq!(
                        formatted(bytes, value, size),
                        expected,
                        "{language} {value} {size}"
                    );
                }
            }
        }
    }

    #[test]
    fn signed_numbers_match_the_c_formatter() {
        for value in [0, 5, -5, 100, i32::MAX, i32::MIN] {
            for size in [1, 2, 3, 12, 24] {
                let mut expected = std::vec![0xa5u8; size];
                unsafe { snprintf(expected.as_mut_ptr().cast(), size, c"%d".as_ptr(), value) };
                assert_eq!(formatted(b"%d", value, size), expected, "{value} {size}");
            }
        }
    }

    #[test]
    fn percent_signs_and_empty_output_are_bounded() {
        assert_eq!(formatted(b"%u%%", 50, 8), b"50%\0\xa5\xa5\xa5\xa5");
        assert_eq!(formatted(b"%i %s%", -3, 8), b"-3 %s%\0\xa5");
        format_number(&mut [], b"%u", 1);
    }
}

mod popup_geometry {
    use super::*;
    use crate::{
        reader::percent::{Controls, Keypad, KEYS},
        scene::{Arena, Command, Error, Kind, Rect, Refresh, TruncatingArena},
    };

    struct Font;
    impl Metrics for Font {
        fn width(&mut self, _: i32, _: &[u8], _: u8) -> i32 {
            unreachable!()
        }

        fn line_height(&mut self, _: i32) -> i32 {
            30
        }
    }
    impl Texts for Font {
        fn present(&self, _: u32) -> Result<bool, Error> {
            Ok(true)
        }

        fn height(&self, handle: u32, _: i32, _: i16, _: u8, _: u8) -> Result<i16, Error> {
            Ok(if handle == READOUT { 46 } else { 30 })
        }
    }

    fn rect(x: i16, y: i16, w: i16, h: i16) -> Rect {
        Rect { x, y, w, h }
    }

    // CrossPoint 2.1.0 UITheme.cpp:103-132 rotates the 40px hints around
    // the X3 bezel (TRBL 9/3/3/3). The last case has touch and no hints.
    // OptionPopup.h:246-272 takes 3/4 width. The keypad keeps the slider
    // width on buttons (EpubReaderPercentSelectionActivity.cpp:219-244).
    fn cases() -> impl Iterator<Item = (Layout, Rect, Rect)> {
        [
            (0, 528, 792, [9, 3, 3, 3], (68, 259, 391), (66, 165, 396)),
            (1, 792, 528, [3, 9, 3, 3], (135, 144, 555), (99, 50, 594)),
            (2, 528, 792, [3, 3, 9, 3], (68, 293, 391), (66, 199, 396)),
            (3, 792, 528, [3, 3, 3, 9], (101, 144, 555), (99, 50, 594)),
            (0, 480, 800, [24, 8, 16, 8], (66, 284, 348), (66, 190, 348)),
        ]
        .into_iter()
        .map(
            |(
                screen_orientation,
                width,
                height,
                [top, right, bottom, left],
                (x, y, w),
                (kx, ky, kw),
            )| {
                let touch = width == 480;
                let layout = Facts {
                    width,
                    height,
                    top,
                    right,
                    bottom,
                    left,
                    metrics: Layout {
                        screen_orientation,
                        touch: touch.into(),
                        body_bold: touch.into(),
                        hints_height: if touch { 0 } else { 40 },
                        popup_padding: 20,
                        popup_gap: 8,
                        popup_side_margin: 20,
                        selection_padding: 12,
                        ..Layout::default()
                    },
                    ..Facts::default()
                }
                .compose(30);
                // SDK option-dialog.h:78-104. Padding 40, title and headline
                // each add a gap. Two 54px buttons or 287px of keypad plus gap.
                (layout, rect(x, y, w, 240), rect(kx, ky, kw, 427))
            },
        )
    }

    #[test]
    fn confirmation_rows() {
        for (layout, card, _) in cases() {
            let mut commands = [Command::default(); 10];
            let mut hits = [Interaction::default(); 3];
            let mut arena = Arena::new(&mut commands, &mut [], &mut hits).unwrap();
            let state = State {
                kind: Screen::Confirmation as u8,
                ..Default::default()
            };
            view(
                &mut arena,
                &state,
                &layout,
                &mut Font,
                &Font,
                Feedback::default(),
            )
            .unwrap();
            let scene = arena.finish(Refresh::Fast, 1).unwrap();
            let mut fills = scene.commands.iter().filter(|c| c.kind == Kind::Fill as u8);
            assert_eq!(fills.next().unwrap().rect, card);
            assert_eq!(scene.interactions[0].rect, card);
            for i in 0..2 {
                let row = rect(card.x + 20, card.y + 104 + i * 62, card.w - 40, 54);
                assert_eq!(fills.next().unwrap().rect, row);
                let hit = scene.interactions[1 + i as usize];
                assert_eq!((hit.rect, hit.action, hit.value), (row, OPTION, i.into()));
            }
            assert!(fills.next().is_none());
        }
    }

    #[test]
    fn keypad_content_band() {
        for (layout, _, card) in cases() {
            let mut commands = [Command::default(); 48];
            let mut hits = Controls::default();
            let mut arena = TruncatingArena::with_hit_sink(&mut commands, &mut hits).unwrap();
            let state = State {
                kind: Screen::Interval as u8,
                ..Default::default()
            };
            interval_view(
                &mut arena,
                &state,
                &layout,
                &mut Font,
                &Font,
                Some(Keypad::default()),
            )
            .unwrap();
            let scene = arena.finish(Refresh::Fast, 1).unwrap();
            let mut fills = scene
                .commands
                .iter()
                .filter(|c| c.kind == Kind::Fill as u8)
                .map(|c| c.rect)
                .collect::<std::vec::Vec<_>>()
                .into_iter();
            assert_eq!(fills.next().unwrap(), card);
            // UIThemeTokens.h:45 uses listTitleBold for the keypad labels.
            let labels = scene
                .commands
                .iter()
                .filter(|c| c.kind == Kind::TextHandle as u8)
                .skip(2);
            assert_eq!(
                labels.map(|c| c.style).collect::<std::vec::Vec<_>>(),
                [layout.body_bold; 11]
            );
            assert_eq!(hits.as_slice()[0].rect, card);
            assert_eq!(
                hits.as_slice().len(),
                if layout.touch != 0 { 13 } else { 1 }
            );
            // SDK option-dialog.h:164-173 anchors 4*68 + 3*5 pixels at bottom - 20.
            let width = (card.w - 40 - 2 * 5) / 3;
            for (i, value) in KEYS.into_iter().enumerate() {
                let x = card.x + 20 + i as i16 % 3 * (width + 5);
                let y = card.y + 120 + i as i16 / 3 * 73;
                let key = rect(x, y, width, 68);
                assert_eq!(fills.next().unwrap(), key);
                if layout.touch != 0 {
                    let hit = hits.as_slice()[1 + i];
                    assert_eq!((hit.rect, hit.action, hit.value), (key, KEYPAD, value));
                }
            }
            assert!(fills.next().is_none());
        }
    }

    #[test]
    fn short_confirmation_follows_selected_option() {
        let (mut layout, _, _) = cases().next().unwrap();
        // At 279px, subtracting two 20px margins leaves one pixel too little
        // for both rows. Only the selected option gets a hit.
        layout.safe.h = 279 + layout.hints_height;
        for selected in [0, 1] {
            let mut commands = [Command::default(); 10];
            let mut hits = [Interaction::default(); 3];
            let mut arena = Arena::new(&mut commands, &mut [], &mut hits).unwrap();
            let state = State {
                kind: Screen::Confirmation as u8,
                selected,
                ..Default::default()
            };
            view(
                &mut arena,
                &state,
                &layout,
                &mut Font,
                &Font,
                Feedback::default(),
            )
            .unwrap();
            let scene = arena.finish(Refresh::Fast, 1).unwrap();
            assert_eq!(scene.interactions.len(), 2);
            assert_eq!(scene.interactions[0].rect, rect(68, 59, 391, 178));
            let option = scene.interactions[1];
            assert_eq!(
                (option.rect, option.value),
                (rect(88, 163, 351, 54), selected.into())
            );
        }
    }
}
