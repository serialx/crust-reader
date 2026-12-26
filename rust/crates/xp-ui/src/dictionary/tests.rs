#![allow(unsafe_code)]
use super::{
    definition, paint, popup,
    selection::{Input, Layout, Painted, State, Word},
};
use crate::{model, scene::Rect};
use xp_core::glyph::{Clip, GlyphTarget};
fn word(x: i16, row: u16, page: u8, rtl: u8) -> Word {
    Word {
        x,
        y: row as i16 * 20,
        width: 20,
        height: 20,
        row,
        pageOffset: page,
        isRtl: rtl,
        text: c"word".as_ptr(),
        characterSpacing: 0,
        pageWordIndex: 0,
        reserved: 0,
        fontId: 0,
        startOffset: 0,
        endOffset: 4,
        style: 0,
        paragraphStart: 0,
        discretionaryHyphen: 0,
    }
}
#[test]
fn original_queued_taps_repeat_wrap_and_overflow() {
    let mut s = State::default();
    let input = |now, pressed, held, released| model::Input {
        now_ms: now,
        pressed,
        held,
        released,
        ..Default::default()
    };
    for frame in [
        input(0, model::SCREEN_RIGHT, model::SCREEN_RIGHT, 0),
        input(40, 0, 0, 0),
        input(90, model::SCREEN_RIGHT, model::SCREEN_RIGHT, 0),
        input(130, 0, 0, 0),
        input(180, 0, 0, model::CONFIRM),
        input(220, model::SCREEN_LEFT, model::SCREEN_LEFT, 0),
        input(250, 0, 0, 0),
    ] {
        assert!(s.poll(frame));
    }
    assert_eq!(s.pending_count, 4);
    assert_eq!(
        [
            s.dequeue(),
            s.dequeue(),
            s.dequeue(),
            s.dequeue(),
            s.dequeue()
        ],
        [2, 2, 16, 1, 0]
    );
    for frame in [
        input(1000, model::SCREEN_RIGHT, model::SCREEN_RIGHT, 0),
        input(1499, 0, model::SCREEN_RIGHT, 0),
        input(1500, 0, model::SCREEN_RIGHT, 0),
        input(2000, 0, model::SCREEN_RIGHT, 0),
        input(2010, 0, 0, 0),
    ] {
        assert!(s.poll(frame));
    }
    assert_eq!(
        [s.dequeue(), s.dequeue(), s.dequeue(), s.dequeue()],
        [2, 2, 2, 0]
    );
    assert!(s.poll(input(
        u32::MAX - 100,
        model::SCREEN_LEFT,
        model::SCREEN_LEFT,
        0
    )));
    assert!(s.poll(input(398, 0, model::SCREEN_LEFT, 0)));
    assert_eq!(s.pending_count, 1);
    assert!(s.poll(input(399, 0, model::SCREEN_LEFT, 0)));
    assert_eq!(s.pending_count, 2);
    s.pending_count = 0;
    for i in 0..16 {
        assert!(s.poll(input(i, model::SCREEN_RIGHT, 0, 0)));
    }
    assert!(!s.poll(input(20, model::SCREEN_LEFT, 0, 0)));
    for _ in 0..16 {
        assert_eq!(s.dequeue(), 2);
    }
    assert_eq!(s.dequeue(), 0);
}
#[test]
fn buttons_keep_rtl_edges_range_back_and_result_action() {
    let words = [word(0, 0, 0, 1), word(30, 0, 0, 1), word(0, 1, 0, 0)];
    let mut s = State::init(&words, 0, 100, -1, 1);
    s.buttons(&words, 2);
    assert_eq!(s.selected, 0);
    s.buttons(&words, 1);
    assert_eq!(s.selected, 1);
    s.buttons(&words, 8);
    assert_eq!(s.selected, 2);
    assert_eq!(s.buttons(&words, 16).kind, 0);
    assert_eq!(s.range_start, 2);
    let result = s.buttons(&words, 16);
    assert_eq!((result.kind, result.action), (2, 0));
    s.buttons(&words, 32);
    assert_eq!(s.range_start, -1);
    assert_eq!(s.buttons(&words, 32).kind, 1);
    s.mode = 2;
    s.range_start = 0;
    assert_eq!(s.buttons(&words, 16).action, 1);
    assert_eq!(s.buttons(&words, 32).kind, 1);
}
#[test]
fn drag_requires_motion_and_one_second_dwell() {
    let words = [word(0, 0, 0, 0), word(0, 1, 0, 0), word(0, 2, 1, 0)];
    let layout = Layout {
        screen: Rect {
            x: 0,
            y: 0,
            w: 200,
            h: 100,
        },
        safe: Rect {
            x: 0,
            y: 0,
            w: 200,
            h: 40,
        },
        line_height: 20,
        touch: 1,
        ..Default::default()
    };
    let mut s = State::init(&words, 0, 200, -1, 0);
    s.update(
        &words,
        &layout,
        Input {
            input: model::Input {
                touch_x: 5,
                touch_y: 5,
                ..Default::default()
            },
            pressed: 1,
            ..Default::default()
        },
    );
    assert_eq!((s.dragging, s.range_start), (1, 0));
    for now in [0, 999] {
        s.update(
            &words,
            &layout,
            Input {
                input: model::Input {
                    touch_x: 5,
                    touch_y: 35,
                    now_ms: now,
                    ..Default::default()
                },
                held: 1,
                ..Default::default()
            },
        );
        assert_eq!(s.page, 0);
    }
    s.update(
        &words,
        &layout,
        Input {
            input: model::Input {
                touch_x: 5,
                touch_y: 35,
                now_ms: 1000,
                ..Default::default()
            },
            held: 1,
            ..Default::default()
        },
    );
    assert_eq!((s.selected, s.page), (2, 1));
    s.update(&words, &layout, Input::default());
    assert_eq!(s.dragging, 0);
}
#[test]
fn definition_repeat_release_and_recursive_back_contract() {
    let mut s = definition::State {
        pages: 5,
        lookup: 1,
        history_depth: 1,
        ..Default::default()
    };
    let frame = |pressed, released, held, held_ms, now_ms| model::Input {
        pressed,
        released,
        held,
        held_ms,
        now_ms,
        ..Default::default()
    };
    s.update(
        frame(model::NAV_NEXT, 0, model::NAV_NEXT, 0, 0),
        false,
        false,
        false,
        528,
        true,
    );
    assert_eq!(s.page, 1);
    s.update(
        frame(0, 0, model::NAV_NEXT, 500, 500),
        false,
        false,
        false,
        528,
        true,
    );
    assert_eq!(s.page, 1);
    s.update(
        frame(0, 0, model::NAV_NEXT, 501, 501),
        false,
        false,
        false,
        528,
        true,
    );
    assert_eq!(s.page, 2);
    s.update(
        frame(0, model::NAV_NEXT, 0, 1000, 1000),
        false,
        false,
        false,
        528,
        true,
    );
    assert_eq!(s.page, 2);
    assert_eq!(
        s.update(
            frame(0, model::BACK, 0, 999, 0),
            false,
            false,
            false,
            528,
            true
        )
        .kind,
        definition::BACK
    );
    assert_eq!(
        s.update(
            frame(0, model::BACK, 0, 1000, 0),
            false,
            false,
            false,
            528,
            true
        )
        .kind,
        definition::CANCEL
    );
    s.history_depth = 0;
    assert_eq!(
        s.update(
            frame(0, model::BACK, 0, 0, 0),
            false,
            false,
            false,
            528,
            true
        )
        .kind,
        definition::FINISH
    );
}
#[test]
fn lookup_errors_and_timer_match_old_dispositions() {
    for (opened, index, result, message, popup_kind) in [
        (false, 0, 0, popup::ERROR, 3),
        (false, 1, 0, popup::LOW_MEMORY, 3),
        (false, 2, 0, popup::READ_FAILED, 3),
        (true, 0, 1, popup::NOT_FOUND, 2),
        (true, 0, 2, popup::LOW_MEMORY, 3),
        (true, 0, 3, popup::DECOMPRESS, 3),
        (true, 0, 4, popup::READ_FAILED, 3),
    ] {
        let mut s = popup::Lookup::new();
        s.result(opened, index, result, false, u32::MAX - 100);
        assert_eq!((s.message, s.popup), (message, popup_kind));
        assert!(!s.expired(1398));
        assert!(s.expired(1399));
        assert_eq!(s.expired_result(1398), None);
        assert_eq!(s.expired_result(1399), Some(popup_kind == 3));
    }
}
#[test]
fn invalid_painter_does_not_write() {
    let mut bytes = [0x5au8; 8];
    let before = bytes;
    let target = GlyphTarget {
        buffer: bytes.as_mut_ptr(),
        buffer_len: 7,
        width: 8,
        height: 8,
        stride: 1,
        origin_y: 0,
        rows: 8,
        clip: Clip {
            left: 0,
            top: 0,
            right: 8,
            bottom: 8,
        },
        orientation: 3,
        plane: 0,
        absolute: 0,
        strip: 0,
        scanning: 0,
    };
    let words = [word(0, 0, 0, 0)];
    let state = State::init(&words, 0, 8, -1, 0);

    assert!(unsafe { paint::paint(&state, &words, &Layout::default(), &target,) }.is_err());
    assert_eq!(bytes, before);
}

#[test]
fn private_wire_rejects_null_records_counts_and_output_before_painting() {
    use super::ffi;
    let mut state = State {
        selected: 71,
        ..Default::default()
    };
    unsafe {
        ffi::selection_init(&mut state, 0, core::ptr::null(), 1, 8, 0, 0);
        assert_eq!(state.selected, 71);
        ffi::selection_init(&mut state, 0, core::ptr::dangling(), 65536, 8, 0, 0);
        assert_eq!(state.selected, 71);
        assert_eq!(
            ffi::selection_paint(
                &state,
                core::ptr::null(),
                1,
                &Layout::default(),
                core::ptr::null()
            ),
            0
        );
        let words = [word(0, 0, 0, 0)];
        let state = State::init(&words, 0, 8, -1, 0);
        let mut next = Painted {
            selected: 71,
            ..Default::default()
        };
        assert_eq!(
            ffi::selection_view(
                &state,
                words.as_ptr(),
                1,
                &Layout::default(),
                &Painted::default(),
                core::ptr::null(),
                &mut next,
                core::ptr::null_mut()
            ),
            0
        );
        assert_eq!(next.selected, 71);
    }
}

#[test]
fn simultaneous_navigation_and_expired_message_keep_repaint() {
    let mut state = definition::State {
        page: 1,
        pages: 3,
        lookup: 1,
        message_visible: 1,
        ..Default::default()
    };
    let effect = state.update(
        model::Input {
            now_ms: 1500,
            released: model::CONFIRM,
            ..Default::default()
        },
        false,
        false,
        false,
        528,
        true,
    );
    assert_eq!((effect.kind, effect.invalidate), (definition::SELECT, 1));
    let effect = state.update(
        model::Input {
            pressed: model::NAV_NEXT | model::NAV_PREVIOUS,
            ..Default::default()
        },
        false,
        false,
        false,
        528,
        true,
    );
    assert_eq!((state.page, effect.invalidate, effect.value), (1, 1, 1));
}
#[test]
fn selection_preserves_existing_ink() {
    let mut words = [word(0, 0, 0, 0)];
    words[0].fontId = 42;
    words[0].style = 3;
    words[0].characterSpacing = -2;
    let state = State::init(&words, 0, 8, -1, 0);
    let layout = Layout {
        screen: Rect {
            x: 0,
            y: 0,
            w: 100,
            h: 100,
        },
        safe: Rect {
            x: 0,
            y: 0,
            w: 100,
            h: 100,
        },
        ..Default::default()
    };
    let mut bytes = [255u8; 8];
    bytes.fill(0x12);
    let target = GlyphTarget {
        buffer: bytes.as_mut_ptr(),
        buffer_len: 8,
        width: 8,
        height: 8,
        stride: 1,
        origin_y: 0,
        rows: 8,
        clip: Clip {
            left: 0,
            top: 0,
            right: 8,
            bottom: 8,
        },
        orientation: 3,
        plane: 0,
        absolute: 0,
        strip: 0,
        scanning: 0,
    };

    unsafe {
        paint::paint(&state, &words, &layout, &target).unwrap();
    }
    assert!(bytes.iter().all(|b| b & !0x12 == 0));
}

#[test]
fn long_selection_view_has_a_fixed_nineteen_command_bound() {
    use crate::{
        ffi::{Buffer, SceneView},
        scene::Command,
    };
    let words = [word(0, 0, 0, 0); 720];
    let mut state = State::init(&words, 0, 528, 0, 719);
    state.range_start = 0;
    state.selected = 719;
    let layout = Layout {
        screen: Rect {
            x: 0,
            y: 0,
            w: 528,
            h: 792,
        },
        safe: Rect {
            x: 0,
            y: 0,
            w: 528,
            h: 760,
        },
        line_height: 20,
        label_width: 80,
        label_height: 20,
        padding: 8,
        touch: 1,
        ..Default::default()
    };
    let mut commands = [Command::default(); 20];
    let mut next = Painted::default();
    let mut scene: SceneView = unsafe { core::mem::zeroed() };
    for capacity in [20, 18] {
        let buffer = Buffer {
            commands: commands.as_mut_ptr(),
            hits: core::ptr::null_mut(),
            command_capacity: capacity,
            hit_capacity: 0,
        };
        let result = unsafe {
            super::ffi::selection_view(
                &state,
                words.as_ptr(),
                720,
                &layout,
                &Painted::default(),
                &buffer,
                &mut next,
                &mut scene,
            )
        };
        assert_eq!(result, if capacity == 20 { 1 } else { 2 });
        assert_eq!(scene.command_count, 19);
    }
}

#[test]
fn touch_selection_draws_and_routes_only_available_actions() {
    use super::{selection::CONFIRMED, view};
    use crate::scene::{Arena, Command, Kind};

    let words = [word(40, 4, 0, 0)];
    let screen = Rect {
        x: 0,
        y: 0,
        w: 300,
        h: 180,
    };
    for (mode, hidden, expected) in [
        (0, 0, &[0_u8, 1, 2][..]),
        (0, 1, &[1, 2][..]),
        (2, 1, &[0][..]),
    ] {
        let mut state = State::init(&words, mode, 300, 0, 0);
        let mut layout = Layout {
            screen,
            safe: screen,
            spacing: 4,
            padding: 4,
            label_width: 40,
            label_height: 18,
            touch: 1,
            ..Layout::default()
        };
        layout.lookup_hidden = hidden;
        let mut commands = [Command::default(); 20];
        let mut arena = Arena::new(&mut commands, &mut [], &mut []).unwrap();
        view::selection(&state, &words, &layout, &Painted::default(), &mut arena).unwrap();
        let scene = arena.finish(crate::scene::Refresh::None, 1).unwrap();
        let buttons = scene
            .commands
            .iter()
            .filter(|c| c.kind == Kind::TextHandle as u8);
        assert_eq!(
            buttons.clone().count(),
            expected.len(),
            "mode={mode}, hidden={hidden}"
        );
        for (button, &action) in buttons.zip(expected) {
            assert_eq!(button.resource, view::LOOKUP + u32::from(action));
            let result = state.update(
                &words,
                &layout,
                Input {
                    input: model::Input {
                        touch_x: button.rect.x + button.rect.w / 2,
                        touch_y: button.rect.y + button.rect.h / 2,
                        ..model::Input::default()
                    },
                    tap: 1,
                    ..Input::default()
                },
            );
            assert_eq!(
                (result.kind, result.action),
                (CONFIRMED, [1, 0, 2][usize::from(action)])
            );
        }
    }
}

#[test]
fn plain_heading_spill_and_wide_glyph_keep_source_offsets() {
    let text = "\u{1}a   bc\n\n字d".as_bytes();
    let mut lines = [(0, 0, false); 5];
    let mut count = 0;
    assert!(super::plain::wrap(
        text,
        3,
        1,
        |span, bold| {
            if span.starts_with("字".as_bytes()) {
                return 5;
            }
            span.len() as i32 + i32::from(bold)
        },
        |start, len, bold| {
            lines[count] = (start, len, bold);
            count += 1;
            true
        },
    ));
    assert_eq!(
        lines,
        [
            (1, 1, true),
            (5, 2, false),
            (8, 0, false),
            (9, 3, false),
            (12, 1, false)
        ]
    );
}

#[test]
fn plain_span_limit_and_rejected_growth_stop_at_the_first_failed_line() {
    let mut bytes = [b' '; 65537];
    bytes[0] = b'a';
    bytes[65536] = b'b';
    let mut lines = 0;
    assert!(!super::plain::wrap(
        &bytes,
        10,
        1,
        |_, _| 1,
        |start, len, _| {
            lines += 1;
            assert_eq!((start, len), (0, 1));
            false
        }
    ));
    assert_eq!(lines, 1);
}

#[test]
fn restored_mixed_range_drags_either_handle_and_crosses_a_page() {
    let words = [
        word(30, 0, 0, 0),
        word(50, 1, 0, 1),
        word(95, 1, 0, 0),
        word(40, 2, 0, 0),
        word(10, 3, 1, 1),
    ];
    let safe = Rect {
        x: 0,
        y: 0,
        w: 180,
        h: 100,
    };
    let layout = Layout {
        safe,
        screen: safe,
        line_height: 20,
        touch: 1,
        ..Default::default()
    };
    let mut state = State::init(&words, 2, 180, 1, 2);
    assert_eq!(state.bounds(), (1, 2));
    let start = state.handle(&words, &layout, 1, true);
    let end = state.handle(&words, &layout, 2, false);
    assert_eq!((start.x, start.y, end.x, end.y), (70, 40, 115, 40));
    let drag = |state: &mut State, handle: Rect, dx: i16, dy: i16| {
        let mut event = Input {
            input: model::Input {
                touch_x: handle.x + 12,
                touch_y: handle.y + 12,
                ..Default::default()
            },
            pressed: 1,
            ..Default::default()
        };
        state.update(&words, &layout, event);
        event.pressed = 0;
        event.held = 1;
        event.input.touch_x += dx;
        event.input.touch_y += dy;
        for now in [0, 1000] {
            event.input.now_ms = now;
            state.update(&words, &layout, event);
        }
        state.update(&words, &layout, Input::default());
    };
    let mut reversed = state;
    drag(&mut reversed, start, -10, 20);
    assert_eq!((reversed.bounds(), reversed.page), ((2, 4), 1));
    drag(&mut state, start, -20, -20);
    assert_eq!((state.bounds(), state.page), ((0, 2), 0));
    drag(&mut state, end, -55, 20);
    assert_eq!((state.bounds(), state.page), ((0, 4), 1));
    let end = state.handle(&words, &layout, 4, false);
    assert_eq!((end.x, end.y), (0, 76));
    assert!(!State::init(&[], 0, 180, -1, -1).valid(&[]));
}

#[test]
fn details_fallback_flattens_breaks_after_compaction() {
    for (source, expected) in [
        ("", ""),
        ("plain\ntext", "plain text"),
        ("<h2>Title</h2><p>A &amp; B<br>C</p>", " Title  A & B C"),
        ("<b title='>'>a</b><!--broken", "a<!--broken"),
        ("a\x01b&#10;&#x1f642; &unknown;", "a b 🙂 &unknown;"),
        ("x\0y <p class='", "x\0y <p class='"),
    ] {
        let mut buf = source.as_bytes().to_vec();
        let n = super::plain::preview(&mut buf, |s| (s == b"&amp;").then_some(b"&"));
        assert_eq!(&buf[..n], expected.as_bytes());
    }
    let mut long = "<p>long</p>".repeat(4096).into_bytes();
    let n = super::plain::preview(&mut long, |_| None);
    assert_eq!(&long[..n], "long  ".repeat(4096).trim_end().as_bytes());
}
