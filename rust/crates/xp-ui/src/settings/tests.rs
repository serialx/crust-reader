use super::{
    hits,
    settings_ffi::{self, DataRow, Services},
    view::Layout,
};
use crate::{
    ffi::{Buffer, SceneView},
    model::ListState,
    scene::{Command, Rect},
};
use core::ffi::{c_char, c_void};
unsafe extern "C" fn row(_: *mut c_void, _: u16, o: *mut DataRow) -> u8 {
    unsafe {
        *o = DataRow {
            label: c"Setting".as_ptr(),
            ..DataRow::default()
        };
    }
    1
}
unsafe extern "C" fn width(_: *mut c_void, _: *const c_char, _: i32, _: u8) -> i32 {
    7
}
unsafe extern "C" fn height(_: *mut c_void, _: *const c_char, _: i32, _: u8, _: u8, _: i16) -> i32 {
    1
}
unsafe extern "C" fn line(_: *mut c_void, _: i32) -> i32 {
    1
}
pub(super) fn services(count: u16) -> Services {
    Services {
        context: core::ptr::null_mut(),
        row: Some(row),
        width: Some(width),
        height: Some(height),
        line: Some(line),
        count,
        reserved: 0,
    }
}
pub(super) fn layout() -> Layout {
    let mut l = Layout {
        kind: 2,
        ..Layout::default()
    };
    l.list.screen = Rect {
        x: 0,
        y: 0,
        w: 480,
        h: 800,
    };
    l.list.area = l.list.screen;
    l.safe = l.list.screen;
    l
}

#[test]
fn typed_preparation_matches_wire_output_and_failed_publication() {
    for kind in 0..12 {
        for touch in 0..2 {
            for capacity in [0, 8, 24, 32, 48, 128] {
                let mut l = layout();
                l.kind = kind;
                l.touch = touch;
                let state = ListState::new(5);
                let mut wire_commands = [Command::default(); 128];
                let mut typed_commands = wire_commands;
                let buffer = Buffer {
                    commands: wire_commands.as_mut_ptr(),
                    hits: core::ptr::null_mut(),
                    command_capacity: capacity,
                    hit_capacity: 0,
                };
                let mut wire_next = ListState::new(555);
                let mut wire_hits = hits::Layout::default();
                let mut scene: SceneView = unsafe { core::mem::zeroed() };
                let wire = unsafe {
                    settings_ffi::view(
                        &state,
                        &l,
                        &services(6),
                        &buffer,
                        &mut wire_next,
                        &mut scene,
                        &mut wire_hits,
                    )
                };
                let mut next = ListState::new(555);
                let mut routing = hits::Layout::default();
                let result = super::view::prepare(
                    &state,
                    &l,
                    &mut services(6),
                    6,
                    &mut typed_commands[..usize::from(capacity)],
                    &mut next,
                    &mut routing,
                );
                if wire == 1 {
                    let prepared = result.expect("wire succeeded");
                    assert_eq!(prepared.command_count, scene.command_count);
                    assert_eq!(prepared.refresh as u8, scene.refresh);
                    assert_eq!(next.selected, wire_next.selected);
                    assert_eq!(next.navigation_revision, wire_next.navigation_revision);
                    assert_eq!(routing.count, wire_hits.count);
                    assert_eq!(routing.disabled, wire_hits.disabled);
                    for i in 0..usize::from(scene.command_count) {
                        assert_eq!(typed_commands[i], wire_commands[i]);
                    }
                    for y in 0..800 {
                        assert_eq!(routing.hit(100, y), wire_hits.hit(100, y));
                    }
                } else {
                    assert_eq!(
                        result.err(),
                        Some(if wire == 2 {
                            crate::scene::Error::Capacity
                        } else {
                            crate::scene::Error::Invalid
                        })
                    );
                    assert_eq!(next.selected, 555);
                    assert_eq!(routing.count, 0);
                }
            }
        }
    }
}
#[test]
fn too_many_visible_rows_preserves_publication() {
    // The real timezone resource table is the longest list in this family.
    let source = include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../../src/util/Timezones.cpp"
    ));
    let count = source
        .lines()
        .filter(|s| s.trim_start().starts_with("{\""))
        .count() as u16;
    assert!(count > 32);
    let mut commands = [Command::default(); 256];
    let buffer = Buffer {
        commands: commands.as_mut_ptr(),
        hits: core::ptr::null_mut(),
        command_capacity: 256,
        hit_capacity: 0,
    };
    let state = ListState::new(0);
    let mut next = ListState::new(555);
    let mut scene = SceneView {
        command_count: 123,
        commands: core::ptr::null(),
        text: core::ptr::null(),
        interactions: core::ptr::null(),
        generation: 0,
        text_len: 0,
        interaction_count: 0,
        refresh: 0,
        reserved: 0,
    };
    let mut hits = hits::Layout {
        count: 9,
        ..hits::Layout::default()
    };
    assert_eq!(
        unsafe {
            settings_ffi::view(
                &state,
                &layout(),
                &services(count),
                &buffer,
                &mut next,
                &mut scene,
                &mut hits,
            )
        },
        2
    );
    assert_eq!(
        (next.selected, scene.command_count, hits.count),
        (555, 123, 9)
    );
}
#[test]
fn invalid_kind_and_callback_do_not_publish() {
    let mut commands = [Command::default(); 128];
    let buffer = Buffer {
        commands: commands.as_mut_ptr(),
        hits: core::ptr::null_mut(),
        command_capacity: 128,
        hit_capacity: 0,
    };
    let state = ListState::new(0);
    let mut next = ListState::new(555);
    let mut scene = SceneView {
        command_count: 123,
        commands: core::ptr::null(),
        text: core::ptr::null(),
        interactions: core::ptr::null(),
        generation: 0,
        text_len: 0,
        interaction_count: 0,
        refresh: 0,
        reserved: 0,
    };
    let mut hits = hits::Layout {
        count: 9,
        ..hits::Layout::default()
    };
    let mut l = layout();
    l.kind = 255;
    assert_eq!(
        unsafe {
            settings_ffi::view(
                &state,
                &l,
                &services(1),
                &buffer,
                &mut next,
                &mut scene,
                &mut hits,
            )
        },
        0
    );
    let mut s = services(1);
    s.row = None;
    assert_eq!(
        unsafe {
            settings_ffi::view(
                &state,
                &layout(),
                &s,
                &buffer,
                &mut next,
                &mut scene,
                &mut hits,
            )
        },
        0
    );
    assert_eq!(
        (next.selected, scene.command_count, hits.count),
        (555, 123, 9)
    );
}
#[test]
fn touch_uses_published_geometry_until_replacement() {
    use crate::scene::{HitSink, Interaction};
    let mut published = hits::Layout::default();
    for i in 0..3 {
        published
            .push(Interaction {
                rect: Rect {
                    x: 0,
                    y: 100 + i * 40,
                    w: 480,
                    h: 36,
                },
                value: i32::from(i),
                action: 1,
                generation: 1,
                inputs: 1,
                flags: 0,
            })
            .unwrap();
    }
    let mut next = hits::Layout::default();
    for i in 0..3 {
        next.push(Interaction {
            rect: Rect {
                x: 0,
                y: 200 + i * 40,
                w: 480,
                h: 36,
            },
            value: i32::from(i) + 10,
            action: 1,
            generation: 1,
            inputs: 1,
            flags: 0,
        })
        .unwrap();
    }
    assert_eq!(published.hit(100, 150).unwrap().value, 1);
    assert!(next.hit(100, 150).is_none());
    published = next;
    assert!(published.hit(100, 150).is_none());
    assert_eq!(published.hit(100, 250).unwrap().value, 11);
}

#[test]
fn long_touch_selects_without_moving_viewport() {
    use crate::model::{Input, ListState};
    let mut state = ListState {
        selected: 0,
        top: 1,
        follow: 0,
        active: 1,
        ..ListState::new(0)
    };
    let next = state;
    let input = Input {
        action: 2,
        value: 1,
        ..Input::default()
    };
    let effect = unsafe { super::settings_ffi::update(&mut state, &input, 8) };
    assert_eq!((effect.kind, effect.value), (4, 1));
    assert_eq!(
        (state.selected, state.active, state.top, state.follow),
        (1, -1, 1, 0)
    );
    state.publish(&next, 0);
    assert_eq!(state.selected, 1);
    for value in [-1, 8] {
        let input = Input {
            action: 2,
            value,
            ..Input::default()
        };
        let effect = unsafe { super::settings_ffi::update(&mut state, &input, 8) };
        assert_eq!(effect.kind, 0);
        assert_eq!(state.selected, 1);
    }
}

#[test]
fn root_list_uses_oriented_bezel_before_hint_reservation() {
    for (width, height, top, right, bottom, left) in [
        (528, 792, 1, 2, 3, 4),
        (792, 528, 4, 1, 2, 3),
        (528, 792, 3, 4, 1, 2),
        (792, 528, 2, 3, 4, 1),
    ] {
        for touch in [0, 1] {
            let mut facts = crate::utility::Facts {
                width,
                height,
                top,
                right,
                bottom,
                left,
                ..Default::default()
            };
            let m = &mut facts.metrics;
            m.touch = touch;
            m.body_font = 17;
            m.small_font = 13;
            m.hints_height = 40;
            m.row_radius = 6;
            m.selection = 1;
            m.body_bold = 1;
            let mut l = Layout {
                tab_height: 39,
                ..Layout::default()
            };
            l.list.row_height = 48;
            l.compose_root(&facts);
            assert_eq!(l.kind, super::protocol::ROOT);
            assert_eq!(
                l.list.screen,
                Rect {
                    x: 0,
                    y: 0,
                    w: width,
                    h: height
                }
            );
            assert_eq!(
                l.list.area,
                Rect {
                    x: left,
                    y: top,
                    w: width - left - right,
                    h: height - top - bottom
                }
            );
            assert_eq!(
                (l.touch, l.list.row_height),
                (touch, if touch == 0 { 48 } else { 0 })
            );
            assert_eq!((l.list.font, l.small_font), (17, 13));
            assert_eq!((l.hints_height, l.tab_height), (40, 39));
            assert_eq!((l.list.radius, l.list.selection, l.list.bold), (6, 1, 1));
        }
    }
}

#[test]
fn manual_clock_sync_only_commits_after_success() {
    use super::{actions::sync, protocol::*};
    use core::cell::Cell;

    for (wifi, success, row, kind, calls) in [
        (false, false, 2, RESET, 0),
        (false, true, 2, RESET, 0),
        (true, false, 3, RESET, 1),
        (true, true, 1, COMMIT, 2),
    ] {
        let steps = Cell::new(0);
        let result = sync(
            wifi,
            || {
                assert_eq!(steps.replace(1), 0);
                success
            },
            || assert_eq!(steps.replace(2), 1),
        );
        assert_eq!((result.value, result.kind, steps.get()), (row, kind, calls));
    }
}

#[test]
fn preview_bar_uses_truncated_book_or_chapter_progress_above_hints() {
    use crate::reader::status::Facts;
    let mut facts = Facts {
        screen_width: 500,
        screen_height: 610,
        margin_left: 12,
        margin_right: 17,
        margin_bottom: 9,
        bar_height: 3,
        ..Facts::default()
    };
    for (mode, width) in [(0, 353), (1, 117)] {
        facts.bar_mode = mode;
        let bar = super::view::preview_bar(&facts).unwrap();
        assert_eq!((bar.x, bar.y, bar.w, bar.h), (12, 598, width, 3));
    }
    facts.bar_mode = 2;
    assert!(super::view::preview_bar(&facts).is_none());
}

#[test]
fn section_child_result_resaves_on_cancel_and_only_language_invalidates_rows() {
    use super::{actions::*, protocol::*};
    for child in [
        ACTION_LANGUAGE,
        ACTION_CUSTOMISE_STATUS_BAR,
        ACTION_CLOCK_SETTINGS,
    ] {
        let result = edit(CHILD_RETURN, child.into(), 0);
        assert_eq!(result.kind, COMMIT);
        assert_eq!(result.invalidate != 0, child == ACTION_LANGUAGE);
    }
    for invalid in [-1, 0, 256, 257, 267] {
        assert_eq!(edit(CHILD_RETURN, invalid, 0).kind, 0);
    }
}
