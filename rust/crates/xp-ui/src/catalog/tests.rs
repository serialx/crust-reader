#![allow(unsafe_code)]
extern crate std;
use self::std::vec::Vec;
use super::state::*;
use crate::model::*;
#[test]
fn original_catalog_dispatch() {
    let golden = include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../../test/ui_catalog/input.golden"
    ));
    for line in golden.lines() {
        let values: Vec<i32> = line
            .split_whitespace()
            .skip(1)
            .map(|n| n.parse().unwrap())
            .collect();
        let [mode, flags, event, consumed, result, pending] = values[..] else {
            panic!("bad fixture");
        };
        let mut s = State::new(BROWSER, -1, 0);
        s.mode = mode as u8;
        s.list.selected = i32::from(flags & 2 != 0);
        s.search_pending = u8::from(flags & 4 != 0);
        let mut input = Input {
            touch_x: 0,
            touch_y: 0,
            ..Input::default()
        };
        let buttons = [
            BACK,
            CONFIRM,
            NAV_NEXT,
            NAV_PREVIOUS,
            PAGE_BACK,
            PAGE_FORWARD,
        ];
        if event < 6 {
            input.pressed = buttons[event as usize];
        } else if event < 12 {
            input.released = buttons[(event - 6) as usize];
        } else if event < 18 {
            input.held = buttons[(event - 12) as usize];
        } else if event == 18 {
            input.touch_flags = TOUCH_RELEASED;
        }
        let e = s.custom(input, flags & 1 != 0, if flags & 8 != 0 { 5 } else { 0 });
        assert_eq!(e.is_some(), consumed != 0, "{line}");
        let actual = e.map_or(0, |e| {
            if e.kind == PAGE {
                if e.value == 2 {
                    10
                } else {
                    11
                }
            } else {
                i32::from(e.kind)
            }
        });
        assert_eq!(actual, result, "{line}");
        assert_eq!(s.search_pending, pending as u8, "{line}");
    }
}
#[test]
fn held_search_clears_after_selection_moves() {
    let mut s = State::new(BROWSER, -1, 0);
    s.list.visible = 4;
    s.list.drawn = 4;
    s.list.drawn_count = 14;
    let press = Input {
        pressed: NAV_PREVIOUS,
        ..Input::default()
    };
    assert_eq!(s.update(press, 14, true, 0).kind, 0);
    assert_eq!(s.search_pending, 1);
    let hold = Input {
        held: NAV_PREVIOUS,
        held_ms: 501,
        now_ms: 501,
        ..Input::default()
    };
    s.update(hold, 14, true, 0);
    assert_ne!(s.list.selected, 0);
    assert_eq!(s.search_pending, 0);
    assert_eq!(
        s.update(
            Input {
                released: NAV_PREVIOUS,
                ..Input::default()
            },
            14,
            true,
            0
        )
        .kind,
        0
    );
}

#[test]
fn transfer_cadence_and_cancel() {
    let mut s = State::new(BROWSER, -1, 0);
    s.mode = DOWNLOADING;
    let e = s.update(
        Input {
            touch_flags: TOUCH_RELEASED,
            action: u32::from(CANCEL_TRANSFER),
            ..Input::default()
        },
        0,
        false,
        0,
    );
    assert_eq!(e.kind, CANCEL_TRANSFER);
    assert_eq!(s.cancel, 1);
}

#[test]
fn original_transfer_and_sleep_policy() {
    let source = include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../../test/ui_catalog/progress.golden"
    ));
    let mut key = None;
    let mut s = State::new(BROWSER, -1, 0);
    for line in source.lines() {
        let fields: Vec<_> = line.split_whitespace().collect();
        let value = |i: usize| fields[i].parse::<u32>().unwrap();
        if fields[0] == "awake" {
            s.mode = value(1) as u8;
            assert_eq!(s.awake(), value(2) != 0, "{line}");
            continue;
        }
        let next = (value(1), value(2));
        if key != Some(next) {
            s.set_mode(DOWNLOADING);
            key = Some(next);
        }
        assert_eq!(
            s.progress(value(3), value(1), value(4)),
            value(5) != 0,
            "{line}"
        );
    }
}

fn popup_services() -> super::ffi::Services {
    use super::ffi;
    use core::ffi::{c_char, c_void};
    unsafe extern "C" fn row(_: *mut c_void, _: u16, _: *mut ffi::DataRow) -> u8 {
        0
    }
    unsafe extern "C" fn text(_: *mut c_void, _: u32) -> *const c_char {
        c"No entries".as_ptr()
    }
    unsafe extern "C" fn width(_: *mut c_void, _: *const c_char, _: i32, _: u8) -> i32 {
        40
    }
    unsafe extern "C" fn height(
        _: *mut c_void,
        _: *const c_char,
        _: i32,
        _: u8,
        _: u8,
        _: i16,
    ) -> i32 {
        24
    }
    unsafe extern "C" fn line(_: *mut c_void, _: i32) -> i32 {
        24
    }
    ffi::Services {
        context: core::ptr::null_mut(),
        row: Some(row),
        text: Some(text),
        width: Some(width),
        height: Some(height),
        line: Some(line),
        count: 0,
        reserved: 0,
    }
}

#[test]
fn hub_options() {
    use super::{state, view};
    use crate::scene::{Arena, Command, Interaction, Kind, Rect, Refresh};
    let services = popup_services();
    let mut state = state::State::new(state::PLUGINS, -1, 0);
    state.popup = 3;
    // UITheme.cpp:103-132 with X3 bezel, 40px hints and a touch board without hints.
    for (width, height, x, y, w, h) in [
        (528, 792, 3, 9, 522, 740),
        (792, 528, 43, 3, 740, 522),
        (528, 792, 3, 43, 522, 740),
        (792, 528, 9, 3, 740, 522),
        (480, 800, 8, 24, 464, 760),
    ] {
        let mut hub = view::Layout {
            safe: Rect { x, y, w, h },
            popup_gap: 8,
            popup_padding: 20,
            popup_side_margin: 20,
            selection_padding: 12,
            ..Default::default()
        };
        hub.list.screen = Rect {
            x: 0,
            y: 0,
            w: width,
            h: height,
        };
        hub.list.area = hub.safe;
        let mut commands = [Command::default(); 12];
        let mut hits = [Interaction::default(); 4];
        let mut arena = Arena::new(&mut commands, &mut [], &mut hits).unwrap();
        view::view(&mut arena, state, hub, services).unwrap();
        let scene = arena.finish(Refresh::Fast, 1).unwrap();
        let mut fills = scene.commands.iter().filter(|c| c.kind == Kind::Fill as u8);
        // OptionPopup.h:246-272. Padding 40, title 24 + 8, three 48 + 8 rows.
        let width = w * 3 / 4;
        let card = Rect {
            x: x + (w - width) / 2,
            y: y + (h - 240) / 2,
            w: width,
            h: 240,
        };
        assert_eq!(fills.next().unwrap().rect, card);
        assert_eq!(scene.interactions[0].rect, card);
        for i in 0..3 {
            let row = Rect {
                x: card.x + 20,
                y: card.y + 60 + i * 56,
                w: card.w - 40,
                h: 48,
            };
            assert_eq!(fills.next().unwrap().rect, row);
            let hit = scene.interactions[1 + i as usize];
            assert_eq!(
                (hit.rect, hit.action, hit.value),
                (row, state::HUB_OPTION.into(), i.into())
            );
        }
        assert!(fills.next().is_none());
    }
}

#[test]
fn failed_view_preserves_publication_and_hit_output() {
    use super::{ffi, hits::Hits, view::Layout};
    use crate::{
        ffi::{Buffer, SceneView},
        scene::{Command, Rect},
    };
    let services = popup_services();
    let state = State::new(BROWSER, -1, 0);
    let mut layout = Layout::default();
    layout.list.screen = Rect {
        x: 0,
        y: 0,
        w: 480,
        h: 800,
    };
    layout.list.area = layout.list.screen;
    let mut commands = [Command::default(); 8];
    let mut buffer = Buffer {
        commands: commands.as_mut_ptr(),
        hits: core::ptr::null_mut(),
        command_capacity: 0,
        hit_capacity: 0,
    };
    let mut next = ListState::new(77);
    let mut scene = SceneView {
        command_count: 77,
        commands: core::ptr::null(),
        text: core::ptr::null(),
        interactions: core::ptr::null(),
        generation: 0,
        text_len: 0,
        interaction_count: 0,
        refresh: 0,
        reserved: 0,
    };
    let mut hits = Hits {
        rows: 7,
        ..Hits::default()
    };
    assert_eq!(
        unsafe {
            ffi::view(
                &state, &layout, &services, &buffer, &mut next, &mut scene, &mut hits,
            )
        },
        2
    );
    assert_eq!((next.selected, scene.command_count, hits.rows), (77, 77, 7));
    buffer.command_capacity = 8;
    buffer.hit_capacity = 1;
    assert_eq!(
        unsafe {
            ffi::view(
                &state, &layout, &services, &buffer, &mut next, &mut scene, &mut hits,
            )
        },
        0
    );
    assert_eq!((next.selected, scene.command_count, hits.rows), (77, 77, 7));
    buffer.hit_capacity = 0;
    assert_eq!(
        unsafe {
            ffi::view(
                &state, &layout, &services, &buffer, &mut next, &mut scene, &mut hits,
            )
        },
        1
    );
    assert_eq!(hits.rows, 0);
    assert!(hits.hit(1, 1).is_none());
}

#[test]
fn frozen_plugin_input_and_paging() {
    let golden = include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../../test/ui_catalog/plugin-input.golden"
    ));
    for line in golden.lines() {
        let fields: Vec<_> = line.split_whitespace().collect();
        let n = |i: usize| fields[i].parse::<u32>().unwrap();
        match fields[0] {
            "window" => {
                let mut w = Window {
                    start: n(1) as usize,
                    limit: n(2) as usize,
                    ..Window::default()
                };
                let mut mask = 0u32;
                for i in 0..n(3) {
                    if w.take(i % 3 != 1) {
                        mask |= 1 << i;
                    }
                }
                assert_eq!((mask, w.more), (n(4), n(5) as u8), "{line}");
            }
            "static" => assert_eq!(n(4) != 0, n(1) == 0 && n(2) == 0 && n(3) == 0),
            "input" => {
                let mut s = State::new(PLUGINS, -1, 0);
                s.mode = n(1) as u8;
                s.auth_next_poll_ms = 100;
                let flags = n(2);
                let input = Input {
                    released: (if flags & 1 != 0 { BACK } else { 0 })
                        | (if flags & 2 != 0 { CONFIRM } else { 0 }),
                    touch_flags: if flags & 4 != 0 { TOUCH_RELEASED } else { 0 },
                    now_ms: if flags & 8 != 0 { 100 } else { 99 },
                    ..Input::default()
                };
                let e = s.custom(input, false, 0).unwrap_or_default();
                assert_eq!(
                    (u32::from(e.kind), u32::from(s.mode)),
                    (n(3), n(4)),
                    "{line}"
                );
            }
            _ => panic!("{line}"),
        }
    }
    for text in [b"{page}".as_slice(), b"{page}{page}", b"a{page}b"] {
        assert_eq!(page_template(text), 1);
    }
    for text in [b"".as_slice(), b"{PAGE}", b"{page", b"page}", b"{pa\0ge}"] {
        assert_eq!(page_template(text), 0);
    }
    for count in [0, 1, 16] {
        for page in [1, 2, 32768, i32::MAX] {
            for flags in [0, MORE, XML, XML | MORE] {
                for row in 0..count + 2 {
                    let mut s = State::new(PLUGINS, -1, 0);
                    s.page = page;
                    s.plugin_flags = flags;
                    let previous = flags & XML == 0 && page > 1;
                    let index = row - i32::from(previous);
                    let expected_page = if index == -1 {
                        page - 1
                    } else if flags & XML == 0 && flags & MORE != 0 && index == count {
                        page.wrapping_add(1)
                    } else {
                        page
                    };
                    assert_eq!(s.item(row, count), index);
                    assert_eq!(s.page, expected_page);
                }
            }
        }
    }
}

#[test]
fn plugin_popup_auth_wrap_and_long_press() {
    let mut s = State::new(PLUGINS, -1, 0);
    s.mode = PLUGIN_PICKER;
    assert_ne!(s.interest(0).pressed & CONFIRM, 0);
    s.long_press = 1;
    s.update(
        Input {
            pressed: CONFIRM,
            ..Input::default()
        },
        3,
        false,
        0,
    );
    assert_eq!(s.long_press, 0);
    s.popup = 1;
    let e = s.update(
        Input {
            pressed: NAV_PREVIOUS,
            ..Input::default()
        },
        3,
        false,
        0,
    );
    assert_eq!((s.popup, e.invalidate), (3, 1));
    let e = s.update(
        Input {
            released: CONFIRM,
            ..Input::default()
        },
        3,
        false,
        0,
    );
    assert_eq!((s.popup, e.kind, e.value), (0, HUB_OPTION, 2));
    s.popup = 1;
    let e = s.update(
        Input {
            touch_flags: TOUCH_RELEASED,
            action: POPUP_CHROME,
            ..Input::default()
        },
        3,
        false,
        0,
    );
    assert_eq!((s.popup, e.kind), (1, 0));
    s.update(
        Input {
            touch_flags: TOUCH_RELEASED,
            ..Input::default()
        },
        3,
        false,
        0,
    );
    assert_eq!(s.popup, 0);
    s.ignore_back = 1;
    assert_eq!(
        s.update(
            Input {
                released: BACK,
                ..Input::default()
            },
            3,
            false,
            0
        )
        .kind,
        0
    );
    assert_eq!(
        s.update(
            Input {
                released: BACK,
                ..Input::default()
            },
            3,
            false,
            0
        )
        .kind,
        1
    );
    s.select(2, false);
    assert_eq!(
        s.update(
            Input {
                held: CONFIRM,
                held_ms: 999,
                ..Input::default()
            },
            3,
            false,
            0
        )
        .kind,
        0
    );
    assert_eq!(
        s.update(
            Input {
                held: CONFIRM,
                held_ms: 1000,
                ..Input::default()
            },
            3,
            false,
            0
        )
        .kind,
        UNINSTALL
    );
    assert_eq!(
        s.update(
            Input {
                released: CONFIRM,
                ..Input::default()
            },
            3,
            false,
            0
        )
        .kind,
        0
    );
    s.mode = AUTH;
    s.auth_next_poll_ms = 4;
    for (now, expected) in [(u32::MAX - 5, 0), (3, 0), (4, POLL_AUTH), (5, POLL_AUTH)] {
        assert_eq!(
            s.update(
                Input {
                    now_ms: now,
                    ..Input::default()
                },
                0,
                false,
                0
            )
            .kind,
            expected
        );
    }
    let e = s.update(
        Input {
            now_ms: 4,
            released: BACK,
            ..Input::default()
        },
        0,
        false,
        0,
    );
    assert_eq!((s.mode, e.kind, e.invalidate), (NO_TOKEN, REDRAW, 1));
}

#[test]
fn plugin_long_press_uses_published_row() {
    use super::hits::Hits;
    use crate::scene::{HitSink, Interaction, Rect};
    let mut hits = Hits::default();
    hits.push(Interaction {
        rect: Rect {
            x: 10,
            y: 80,
            w: 200,
            h: 48,
        },
        action: 1,
        value: 4,
        ..Interaction::default()
    })
    .unwrap();
    let row = hits.hit(20, 90).unwrap();
    let mut s = State::new(PLUGINS, -1, 0);
    s.mode = PLUGIN_PICKER;
    let effect = s.update(
        Input {
            action: u32::from(UNINSTALL),
            value: row.value,
            touch_flags: TOUCH_RELEASED,
            touch_x: 20,
            touch_y: 90,
            ..Input::default()
        },
        8,
        false,
        0,
    );
    assert_eq!(
        (effect.kind, effect.value, s.list.selected),
        (UNINSTALL, 4, 4)
    );
    assert!(hits.hit(20, 140).is_none());
}

#[test]
fn opds_selection_and_editor_return() {
    use SelectionAction::*;
    for servers in 0..=8 {
        for picker in [false, true] {
            let mut s = State::new(SERVERS, -1, picker.into());
            let activate = |s: &mut State, row| {
                s.selection(FOLLOW, row);
                s.selection(SERVER_ACTIVATE, servers)
            };
            assert_eq!(s.selection(SERVER_ENTER, 0), (ReloadAndReset, 0));
            for index in 0..servers {
                let action = if picker { Browse } else { Edit };
                assert_eq!(activate(&mut s, index), (action, index));
                assert_eq!(s.list.selected, index);
            }
            let add = if picker { AddFromPicker } else { Edit };
            assert_eq!(activate(&mut s, servers), (add, -1));
            assert_eq!(s.list.selected, servers);
            let reload = if picker { Reload } else { ReloadAndReset };
            assert_eq!(s.selection(SERVER_EDITOR_RETURN, 0), (reload, 0));
            assert_eq!(s.list.selected, servers);
            if !picker {
                assert_eq!(activate(&mut s, servers + 1), (Folder, 0));
                assert_eq!(activate(&mut s, servers + 2), (Format, 0));
            }
            // Out-of-range positive rows fell through to Add. A negative
            // picker row must still pass the native checked lookup.
            assert_eq!(activate(&mut s, i32::MAX), (add, -1));
            if picker {
                assert_eq!(activate(&mut s, -1), (Browse, -1));
            }
        }
    }
}

#[test]
fn catalog_selection_events_are_scoped_to_servers() {
    for kind in [BROWSER, PLUGINS, HUB, EDITOR] {
        let mut s = State::new(kind, -1, 0);
        s.selection(FOLLOW, 3);
        for event in [SERVER_ENTER, SERVER_ACTIVATE, SERVER_EDITOR_RETURN, u8::MAX] {
            assert_eq!(s.selection(event, 0), (SelectionAction::None, 0));
            assert_eq!(s.list.selected, 3);
        }
        s.selection(RESET, 0);
        assert_eq!(s.list.selected, 0);
    }
}

#[test]
fn catalog_driver_routes_published_controls_and_feedback() {
    use super::{
        driver::{self, Action, Event, Facts, Feedback},
        hits::Hits,
    };
    use crate::{runtime::SceneGate, scene::Rect};

    let gate = SceneGate::default();
    let facts = Facts {
        count: 3,
        search: 1,
        pages: 4,
    };
    let release = Input {
        touch_flags: TOUCH_RELEASED,
        ..Input::default()
    };
    for (kind, mode, control, expected) in [
        (SERVERS, BROWSING, 1, Action::Activate),
        (EDITOR, BROWSING, 1, Action::Activate),
        (BROWSER, BROWSING, SEARCH, Action::Search),
        (BROWSER, BROWSING, PAGE, Action::Page),
        (
            BROWSER,
            DOWNLOADING,
            CANCEL_TRANSFER,
            Action::CancelTransfer,
        ),
        (PLUGINS, BROWSING, SEARCH, Action::Search),
        (HUB, DOWNLOADING, CANCEL_TRANSFER, Action::CancelTransfer),
    ] {
        let mut state = State::new(kind, 0, 0);
        state.set_mode(mode);
        let mut hits = Hits::default();
        hits.control_count = 1;
        hits.controls[0].rect = Rect {
            x: 0,
            y: 0,
            w: 10,
            h: 10,
        };
        hits.controls[0].action = u32::from(control);
        hits.controls[0].value = 2;
        let closed = driver::update(&mut state, &gate, None, Event::Frame(release), facts);
        assert_eq!(
            (closed.action, closed.feedback),
            (Action::None, Feedback::None)
        );
        let open = driver::update(&mut state, &gate, Some(&hits), Event::Frame(release), facts);
        assert_eq!((open.action, open.feedback), (expected, Feedback::Tap));
        if matches!(expected, Action::Activate | Action::Page) {
            assert_eq!(open.value, 2);
        }
    }
}

#[test]
fn catalog_driver_rejection_isolates_back_and_suppresses_held_contact() {
    use super::driver::{self, Action, Event, Facts, Feedback};
    use crate::runtime::{Publication, SceneGate};
    let mut state = State::new(PLUGINS, 0, 0);
    state.set_mode(PLUGIN_PICKER);
    assert!(driver::long_touch(&state));
    let stale = state;
    state.popup = 1;
    assert!(!driver::long_touch(&state));
    state.list.active = 2;
    state.list.pending_scroll = 3;
    state.list.last_repeat = 42;
    state.long_press = 1;
    state.search_pending = 1;
    let mut gate = SceneGate::default();
    driver::reject(&mut state, &mut gate, false);
    assert_eq!(
        (
            state.list.active,
            state.list.pending_scroll,
            state.list.last_repeat,
            state.long_press,
            state.search_pending
        ),
        (-1, 0, 0, 0, 0)
    );
    assert_eq!(
        driver::publish(&mut state, &mut gate, &stale, &stale.list),
        Publication::Stale
    );
    let held = Input {
        held: CONFIRM,
        touch_flags: TOUCH_HELD,
        ..Input::default()
    };
    assert!(gate.input(&held).consume);
    let ignored = driver::update(
        &mut state,
        &gate,
        None,
        Event::Rejected(held),
        Facts::default(),
    );
    assert_eq!(ignored.action, Action::None);
    assert_eq!(state.popup, 1);
    let mixed = Input {
        released: BACK | CONFIRM,
        touch_flags: TOUCH_RELEASED,
        ..Input::default()
    };
    let back = driver::update(
        &mut state,
        &gate,
        None,
        Event::Rejected(mixed),
        Facts::default(),
    );
    assert_eq!((back.action, back.feedback), (Action::None, Feedback::None));
    assert!(back.invalidate);
    assert_eq!(state.popup, 0);
    let current = state;
    assert_eq!(
        driver::publish(&mut state, &mut gate, &current, &current.list),
        Publication::Current
    );
    assert!(gate.input(&mixed).consume);
    assert!(!gate.input(&mixed).consume);
}

#[test]
fn catalog_publication_preserves_input_during_layout() {
    use super::driver;
    use crate::runtime::{Publication, SceneGate};
    let mut gate = SceneGate::default();
    let mut state = State::new(BROWSER, -1, 0);
    state.list.scroll(3);
    let painted = state;
    let next = ListState {
        top: 3,
        ..painted.list
    };
    state.list.scroll(2);
    assert_eq!(
        driver::publish(&mut state, &mut gate, &painted, &next),
        Publication::Current
    );
    assert_eq!((state.list.top, state.list.pending_scroll), (3, 2));

    let painted = state;
    state.select(5, false);
    assert_eq!(
        driver::publish(&mut state, &mut gate, &painted, &painted.list),
        Publication::Current
    );
    assert_eq!(
        (
            state.list.selected,
            state.list.follow,
            state.list.pending_scroll
        ),
        (5, 1, 2)
    );
}

#[test]
fn catalog_resident_rejection_waits_for_a_new_edge() {
    use super::driver;
    use crate::runtime::SceneGate;
    let mut state = State::new(EDITOR, 0, 0);
    let mut gate = SceneGate::default();
    driver::reject(&mut state, &mut gate, true);
    let held = Input {
        held: CONFIRM,
        ..Input::default()
    };
    assert!(!gate.input(&held).retry);
    assert!(!gate.input(&Input::default()).retry);
    let press = Input {
        pressed: CONFIRM,
        ..held
    };
    assert!(gate.input(&press).retry);
    assert!(!gate.input(&press).retry);
}

#[test]
fn network_delivery_is_scoped_to_network_catalogs() {
    use super::{driver, network};
    for (action, expected) in [
        (driver::Action::Search, network::Input::Search),
        (driver::Action::Retry, network::Input::Retry),
        (driver::Action::CancelTransfer, network::Input::Cancel),
        (driver::Action::Back, network::Input::Ignore),
    ] {
        let delivery = driver::Delivery {
            action,
            value: 0,
            invalidate: false,
            feedback: driver::Feedback::None,
        };
        for kind in [SERVERS, EDITOR, u8::MAX] {
            assert_eq!(network::input(kind, &delivery), network::Input::Ignore);
        }
        for kind in [BROWSER, PLUGINS, HUB] {
            assert_eq!(network::input(kind, &delivery), expected);
        }
    }
}

#[test]
fn network_home_only_overrides_an_aborted_transfer() {
    use super::network::{next, Command, Event};
    for (result, expected) in [
        (0, Command::Complete),
        (1, Command::DownloadFailed),
        (2, Command::DownloadFailed),
        (3, Command::Home),
        (4, Command::DownloadFailed),
        (5, Command::RequestTooLarge),
        (u32::MAX, Command::DownloadFailed),
    ] {
        assert_eq!(next(None, Event::Finish { result, home: true }), expected);
    }
}
