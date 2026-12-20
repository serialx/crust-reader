#![feature(optimize_attribute)]
#[path = "../../xp-ffi/src/app/stable_owner.rs"]
mod stable_owner;
mod app {
    pub(crate) mod status_preview {
        pub(crate) enum Draw {}
        impl Draw {
            pub(crate) fn requested(&self) -> bool {
                match *self {}
            }
            pub(crate) fn record(&mut self, _: &mut crate::ui_plan::Plan) -> bool {
                match *self {}
            }
        }
    }
    pub(crate) use super::stable_owner;
}
#[path = "../../xp-ffi/src/placement.rs"]
mod placement;
#[path = "../../xp-ffi/src/ui_plan.rs"]
mod ui_plan;

use ui_plan::*;
use xp_core::{
    font::raw::Glyph,
    glyph::{Clip, Draw, GlyphTarget, Surface},
    strip::Strip,
};
use xp_ui::{
    draw,
    scene::{Command, Kind, Rect},
};

fn target(bytes: &mut [u8], top: i32, rows: i32, orientation: u8) -> GlyphTarget {
    GlyphTarget {
        buffer: bytes.as_mut_ptr(),
        buffer_len: bytes.len() as u32,
        width: 31,
        height: 19,
        stride: 5,
        origin_y: top,
        rows,
        orientation,
        clip: Clip {
            left: 2,
            right: 24,
            top: 3,
            bottom: 25,
        },
        strip: 1,
        scanning: 0,
        plane: 0,
        absolute: 0,
    }
}
#[test]
fn record_shapes_and_glyphs_on_arbitrary_underlay() {
    let mut seed = 19973u32;
    let background: [u8; 95] = core::array::from_fn(|_| {
        seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
        (seed >> 24) as u8
    });
    let bitmap = [
        0x5a, 0xad, 0xa1, 0x4e, 0xc3, 0x75, 0xa2, 0xdc, 0x1a, 0xed, 0xc1, 0x55, 0xab, 0xcd, 0x13,
        0xff, 0x17, 0x80,
    ];
    unsafe {
        for orientation in 0..4 {
            let plan = xp_ui_plan_create(31, 19, 24576);
            assert!(!plan.is_null());
            let mut unused = [];
            let t = target(&mut unused, 0, 19, orientation);
            let commands = [
                Command {
                    kind: Kind::Fill as u8,
                    rect: Rect {
                        x: 1,
                        y: 2,
                        w: 26,
                        h: 19,
                    },
                    paint: 3,
                    ..Command::default()
                },
                Command {
                    kind: Kind::Stroke as u8,
                    rect: Rect {
                        x: 3,
                        y: 4,
                        w: 16,
                        h: 10,
                    },
                    paint: 0,
                    width: 2,
                    radius: 4,
                    ..Command::default()
                },
                Command {
                    kind: Kind::Line as u8,
                    rect: Rect {
                        x: 6,
                        y: 9,
                        w: 19,
                        h: -6,
                    },
                    paint: 1,
                    width: 2,
                    ..Command::default()
                },
            ];
            for c in &commands {
                assert!(xp_ui_plan_shape(&mut *plan, c, t.clip, orientation));
            }
            let glyph = |k: u8, black: u8| Draw {
                glyph: Glyph {
                    width: 9,
                    height: 8,
                    advance_x: 0,
                    left: 1,
                    top: 7,
                    data_offset: 0,
                    data_length: 18,
                },
                x: 8,
                y: 13 + i32::from(k),
                ascender: 8,
                scale_num: if k != 0 { 3 } else { 1 },
                scale_den: if k != 0 { 4 } else { 1 },
                scale256: 256,
                kind: k,
                two_bit: 1,
                state: black,
                solid: 0,
            };
            for k in 0..3 {
                for ink in 0..2 {
                    (*plan).glyph(&glyph(k, ink), &bitmap, false, &t).unwrap();
                }
            }
            for y in 0..19 {
                for n in 1..=19 - y {
                    let mut expected = background;
                    let mut actual = background;
                    let start = (y * 5) as usize;
                    let end = ((y + n) * 5) as usize;
                    let eb = &mut expected[start..end];
                    for c in &commands {
                        let t = target(eb, y, n, orientation);
                        draw::geometry(&mut Strip::new(t, eb).unwrap(), c);
                    }
                    for k in 0..3 {
                        for ink in 0..2 {
                            let t = target(eb, y, n, orientation);
                            assert!(Surface::new(&t, eb).unwrap().draw(&bitmap, &glyph(k, ink)));
                        }
                    }
                    assert!(xp_ui_plan_replay(
                        &*plan,
                        &target(&mut actual[start..end], y, n, orientation)
                    ));
                    assert_eq!(actual, expected, "orientation {orientation} band {y}/{n}");
                }
            }
            // Off-screen metrics never require a bitmap. Visible pending ink
            // allows recording more shapes but must block all replay.
            let mut bytes = background;
            let dst = target(&mut bytes, 0, 19, orientation);
            let mut pending = glyph(0, 1);
            pending.x = 100;
            let key = Some((10, 0, 65));
            (*plan).place(&pending, &[], false, &t, key).unwrap();
            assert!(xp_ui_plan_replay(&*plan, &dst));
            pending.x = 8;
            (*plan).place(&pending, &[], false, &t, key).unwrap();
            assert!(xp_ui_plan_shape(
                &mut *plan,
                &commands[0],
                t.clip,
                orientation
            ));
            let before = bytes;
            assert!(!xp_ui_plan_replay(&*plan, &dst));
            assert_eq!(before, bytes);
            xp_ui_plan_drop(plan);
        }
    }
}
#[test]
fn failed_plan_leaves_destination_intact() {
    unsafe {
        let plan = xp_ui_plan_create(31, 19, 2048);
        let c = Command {
            rect: Rect {
                x: 0,
                y: 0,
                w: 21,
                h: 17,
            },
            ..Command::default()
        };
        let mut bytes = [0x5a; 95];
        let t = target(&mut bytes, 0, 19, 3);
        while xp_ui_plan_shape(&mut *plan, &c, t.clip, 3) {}
        assert!(!xp_ui_plan_replay(&*plan, &t));
        assert_eq!(bytes, [0x5a; 95]);
        assert!(xp_ui_plan_bytes(&*plan) <= 2048);
        xp_ui_plan_drop(plan);
    }
}

#[test]
fn bitmaps_and_triangles_hold_their_inputs_and_replay_in_order() {
    let untouched = [0xad; 95];
    for orientation in 0..4 {
        for rotation in 0..4 {
            for (mode, (rw, rh)) in (0..=6).flat_map(|m| [(m, (7, 5)), (m, (2, 2)), (m, (12, 6))]) {
                for flags in [0, 1, 2, 3, 4] {
                    let mut bits = [0b1001_0000, 0b0101_0000, 0b1010_0000];
                    let original = bits;
                    let mut layout = untouched;
                    let t = target(&mut layout, 0, 19, orientation);
                    unsafe {
                        let plan = xp_ui_plan_create(31, 19, 24576);
                        xp_ui_plan_triangle(
                            &mut *plan,
                            Triangle {
                                coordinates: [3, 3, 12, 3, 3, 12],
                            },
                            t.clip,
                            orientation,
                            0,
                        );
                        let image = Image {
                            bits: bits.as_ptr(),
                            rect: Rect {
                                x: 4,
                                y: 5,
                                w: rw as i16,
                                h: rh as i16,
                            },
                            width: 4,
                            height: 3,
                            mode,
                            rotation,
                            flags,
                        };
                        xp_ui_plan_image(&mut *plan, &image, t.clip, orientation, false);
                        bits.fill(0);
                        for y in 0..19 {
                            for n in 1..=19 - y {
                                let mut expected = untouched;
                                let mut actual = untouched;
                                let range = (5 * y) as usize..(5 * (y + n)) as usize;
                                let eb = &mut expected[range.clone()];
                                let t = target(eb, y, n, orientation);
                                let mut scalar = Surface::new(&t, eb).unwrap();
                                for row in 4..=12 {
                                    for x in 3..=15 - row {
                                        scalar.pixel(x, row, true);
                                    }
                                }
                                let (w, h) = if rotation & 1 == 0 { (4, 3) } else { (3, 4) };
                                let (dw, dh) = match mode {
                                    0 => (w, h),
                                    1 | 4 => (rw, rh),
                                    2 | 3 => {
                                        let a = rw * 256 / w;
                                        let b = rh * 256 / h;
                                        let scale = if mode == 2 { a.min(b) } else { a.max(b) };
                                        (w * scale / 256, h * scale / 256)
                                    }
                                    5 => (rw, rh.min(h)),
                                    _ => (rw.min(w), rh),
                                };
                                let origin = if mode >= 4 {
                                    (0, 0)
                                } else {
                                    ((rw - dw) / 2, (rh - dh) / 2)
                                };
                                for dy in 0..rh {
                                    for dx in 0..rw {
                                        let (x, y) = (dx - origin.0, dy - origin.1);
                                        if x < 0 || y < 0 || x >= dw || y >= dh {
                                            continue;
                                        }
                                        let (u, v) = if mode >= 4 {
                                            (x % w, y % h)
                                        } else {
                                            (x * w / dw, y * h / dh)
                                        };
                                        let (sx, sy) = match rotation {
                                            1 => (v, 2 - u),
                                            2 => (3 - u, 2 - v),
                                            3 => (3 - v, u),
                                            _ => (u, v),
                                        };
                                        let bit = original[sy as usize] & (0x80 >> sx) != 0;
                                        if flags == 4 {
                                            scalar.pixel(4 + dx, 5 + dy, !bit);
                                        } else if bit != (flags & 1 != 0) {
                                            scalar.pixel(4 + dx, 5 + dy, flags & 2 == 0);
                                        }
                                    }
                                }
                                let dest = target(&mut actual[range], y, n, orientation);
                                assert!(xp_ui_plan_replay(&*plan, &dest));
                                assert_eq!(actual, expected, "band {y}/{n} orientation {orientation} rotation {rotation} flags {flags} mode {mode}");
                            }
                        }
                        xp_ui_plan_drop(plan);
                    }
                }
            }
        }
    }
}

mod allocations {
    use std::alloc::{GlobalAlloc, Layout, System};
    use std::cell::Cell;

    thread_local! {
        static WATCH: Cell<Option<(usize, usize)>> = const { Cell::new(None) };
    }
    struct AllocationFault;
    #[global_allocator]
    static ALLOCATOR: AllocationFault = AllocationFault;
    unsafe impl GlobalAlloc for AllocationFault {
        unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
            if WATCH
                .try_with(|watch| {
                    let Some((seen, fail_at)) = watch.get() else {
                        return false;
                    };
                    watch.set(Some((seen + 1, fail_at)));
                    seen == fail_at
                })
                .unwrap_or(false)
            {
                return std::ptr::null_mut();
            }
            unsafe { System.alloc(layout) }
        }
        unsafe fn dealloc(&self, pointer: *mut u8, layout: Layout) {
            unsafe { System.dealloc(pointer, layout) }
        }
    }
    pub(super) fn count(fail_at: usize, run: impl FnOnce()) -> usize {
        WATCH.set(Some((0, fail_at)));
        struct Clear;
        impl Drop for Clear {
            fn drop(&mut self) {
                WATCH.set(None);
            }
        }
        let _clear = Clear;
        run();
        WATCH.get().unwrap().0
    }
}

#[test]
fn every_preparation_allocation_can_fail_before_publication() {
    fn update(fail_at: usize) -> (usize, bool) {
        let mut surface = [0xbd; 95];
        let t = target(&mut surface, 0, 19, 3);
        let mut published = false;
        let seen = allocations::count(fail_at, || unsafe {
            let plan = xp_ui_plan_create(31, 19, 24576);
            if plan.is_null() {
                return;
            }
            let bits = [0xa5, 0x36, 0xf4, 0xcd];
            let image = Image {
                bits: bits.as_ptr(),
                rect: Rect {
                    x: 5,
                    y: 4,
                    w: 8,
                    h: 4,
                },
                width: 8,
                height: 4,
                mode: 0,
                rotation: 0,
                flags: 4,
            };
            xp_ui_plan_image(&mut *plan, &image, t.clip, 3, false);
            for _ in 0..60 {
                xp_ui_plan_triangle(
                    &mut *plan,
                    Triangle {
                        coordinates: [3, 3, 12, 3, 3, 12],
                    },
                    t.clip,
                    3,
                    0,
                );
            }
            published = xp_ui_plan_replay(&*plan, &t);
            xp_ui_plan_drop(plan);
        });
        assert_eq!(surface == [0xbd; 95], !published);
        (seen, published)
    }
    let (count, published) = update(usize::MAX);
    assert!(published && count >= 4);
    for failed in 0..count {
        assert!(!update(failed).1, "refused allocation {failed}");
    }
    unsafe {
        let plan = xp_ui_plan_create(31, 19, 24576);
        xp_ui_plan_clear(&mut *plan, 0xa5);
        let mut bytes = [0; 95];
        let t = target(&mut bytes, 0, 19, 3);
        assert_eq!(
            allocations::count(0, || {
                assert!(xp_ui_plan_replay(&*plan, &t));
            }),
            0
        );
        assert_eq!(bytes, [0xa5; 95]);
        xp_ui_plan_drop(plan);
    }
}

#[test]
fn scene_scopes_bindings_and_rejection() {
    use core::{ffi::c_void, ptr};
    use xp_ui::ffi::SceneView;
    unsafe extern "C" fn valid(_: *mut c_void, id: u32, generation: u32) -> bool {
        id == 1 && generation == 17
    }
    unsafe extern "C" fn resource(
        raw: *mut c_void,
        plan: *mut Plan,
        cmd: &Command,
        clip: Rect,
        _: *const u8,
        _: usize,
    ) -> bool {
        let count = &mut *raw.cast::<u32>();
        *count += 1;
        assert_eq!(
            cmd.rect,
            Rect {
                x: 8,
                y: 5,
                w: 3,
                h: 3
            }
        );
        assert_eq!(
            clip,
            Rect {
                x: 7,
                y: 5,
                w: 2,
                h: 4
            }
        );
        let c = Command {
            kind: Kind::Fill as u8,
            paint: 0,
            ..*cmd
        };
        xp_ui_plan_shape(
            &mut *plan,
            &c,
            Clip {
                left: 7,
                top: 5,
                right: 9,
                bottom: 9,
            },
            3,
        )
    }
    let mut commands = [
        Command {
            kind: Kind::Translate as u8,
            rect: Rect {
                x: 4,
                y: 2,
                w: 0,
                h: 0,
            },
            ..Command::default()
        },
        Command {
            kind: Kind::Clip as u8,
            rect: Rect {
                x: 3,
                y: 3,
                w: 2,
                h: 4,
            },
            ..Command::default()
        },
        Command {
            kind: Kind::Bitmap as u8,
            rect: Rect {
                x: 4,
                y: 3,
                w: 3,
                h: 3,
            },
            resource: 1,
            generation: 17,
            ..Command::default()
        },
        Command {
            kind: Kind::Pop as u8,
            ..Command::default()
        },
        Command {
            kind: Kind::Pop as u8,
            ..Command::default()
        },
    ];
    let mut calls = 0u32;
    let callbacks = Recorder {
        preview: core::ptr::null_mut(),
        context: ptr::addr_of_mut!(calls).cast(),
        valid: Some(valid),
        resource: Some(resource),
    };
    for stale in [false, true] {
        if stale {
            commands[2].generation += 1;
        }
        let scene = SceneView {
            commands: commands.as_ptr(),
            command_count: commands.len() as u16,
            text: ptr::null(),
            text_len: 0,
            interactions: ptr::null(),
            interaction_count: 0,
            generation: 17,
            refresh: 0,
            reserved: 0,
        };
        unsafe {
            let plan = xp_ui_plan_create(31, 19, 24576);
            assert_eq!(
                xp_ui_plan_scene(
                    plan,
                    &scene,
                    3,
                    Clip {
                        left: 0,
                        top: 0,
                        right: 31,
                        bottom: 19
                    },
                    &callbacks,
                    None,
                ),
                !stale
            );
            let mut bytes = [0xff; 95];
            let t = target(&mut bytes, 0, 19, 3);
            assert_eq!(xp_ui_plan_replay(&*plan, &t), !stale);
            let mut expected = [0xff; 95];
            if !stale {
                for y in 5..8 {
                    expected[y * 5 + 1] = 0x7f;
                }
            }
            assert_eq!(bytes, expected);
            xp_ui_plan_drop(plan);
        }
    }
    assert_eq!(calls, 1);
}

#[test]
fn staged_bitmap_owns_only_visible_source_coverage() {
    unsafe {
        for (orientation, left) in (0..4).flat_map(|o| [(o, 5), (o, 8)]) {
            let plan = xp_ui_plan_create(31, 19, 24 * 1024);
            let rect = Rect {
                x: left,
                y: 7,
                w: 9,
                h: 3,
            };
            let source = xp_ui_plan_stage_mask(&mut *plan, rect, orientation, false);
            assert!(!source.is_null());
            let data = core::slice::from_raw_parts_mut(source, 6);
            assert_eq!(data, [0u8; 6]);
            data.copy_from_slice(&[0x81, 0xff, 0, 0x7f, 0x42, 0]);
            let mut expected = [0x99; 95];
            let mut actual = expected;
            let t = target(&mut expected, 0, 19, orientation);
            let mut scalar = Surface::new(&t, &mut expected).unwrap();
            for (dx, y) in [(0, 7), (7, 7), (8, 7), (1, 9), (6, 9)] {
                scalar.pixel(i32::from(left) + dx, y, true);
            }
            let t = target(&mut actual, 0, 19, orientation);
            assert!(xp_ui_plan_replay(&*plan, &t));
            assert_eq!(expected, actual);
            xp_ui_plan_drop(plan);
        }
    }
}

#[test]
fn signature_tracks_reopened_image_content_across_owners() {
    unsafe fn signature(bits: &[u8], borrow: bool) -> u32 {
        let plan = xp_ui_plan_create(31, 19, 24576);
        let t = target(&mut [], 0, 19, 3);
        let image = Image {
            bits: bits.as_ptr(),
            rect: Rect {
                x: 2,
                y: 3,
                w: 9,
                h: 2,
            },
            width: 9,
            height: 2,
            mode: 0,
            rotation: 0,
            flags: 0,
        };
        xp_ui_plan_image(&mut *plan, &image, t.clip, 3, borrow);
        assert!(xp_ui_plan_ready(&*plan));
        let value = xp_ui_plan_signature(&*plan, 2166136261);
        xp_ui_plan_drop(plan);
        value
    }
    let first = vec![0xca, 0x80, 0xcc, 0x00];
    let mut reopened = first.clone();
    unsafe {
        let value = signature(&first, true);
        assert_eq!(value, signature(&reopened, false));
        reopened[1] ^= 0x7f;
        assert_eq!(value, signature(&reopened, true));
        reopened[2] ^= 0x10;
        assert_ne!(value, signature(&reopened, false));
    }
}

#[test]
fn committed_sample_selects_the_same_header_on_every_replay() {
    unsafe {
        let plan = xp_ui_plan_create(31, 19, 24576);
        let owner = &mut *plan;
        let mut page = [0; 95];
        let full = target(&mut page, 0, 19, 3);
        let clip = full.clip;
        xp_ui_plan_clear(owner, 0xff);
        let sample = owner
            .layer(
                Box::new(u32::MAX),
                0,
                Rect {
                    x: 0,
                    y: 0,
                    w: 31,
                    h: 5,
                },
                clip,
                3,
                |_, _, _| {},
                |p, hash| hash.bytes(&(*p.cast::<u32>()).to_le_bytes()),
            )
            .unwrap();
        let header = owner.last_header();
        for (value, x) in [(7, 2), (42, 13)] {
            let start = owner.begin_group(sample, value).unwrap();
            assert!(xp_ui_plan_shape(
                owner,
                &Command {
                    rect: Rect {
                        x,
                        y: 4,
                        w: 2,
                        h: 2
                    },
                    ..Default::default()
                },
                clip,
                3
            ));
            owner.end_group(start).unwrap();
        }
        owner.move_to_end(header).unwrap();
        let mut sensor = 42;
        *sample = sensor;
        let digest = xp_ui_plan_signature(owner, 1);
        assert!(xp_ui_plan_replay(owner, &full));
        let first = page;
        sensor = 7;
        page.fill(0);
        assert!(xp_ui_plan_replay(owner, &full));
        assert_eq!(page, first);
        assert_eq!(xp_ui_plan_signature(owner, 1), digest);
        assert_eq!(first[20], 0xff);
        assert_ne!(first[21], 0xff);
        assert_ne!(sensor, *sample);
        xp_ui_plan_drop(plan);
    }
}

#[test]
fn list_window_ignores_footer_run_splits_but_tracks_changed_header_ink() {
    fn columns(header: u8, rows: usize) -> [u32; 99] {
        let mut t = target(&mut [], 0, 528, 0);
        t.width = 792;
        t.height = 528;
        t.stride = 99;
        t.clip = Clip {
            left: 0,
            top: 0,
            right: 528,
            bottom: 792,
        };
        unsafe {
            let plan = xp_ui_plan_create(792, 528, 24576);
            assert!(!plan.is_null());
            let draw = |x, y, bits| {
                let d = Draw {
                    glyph: Glyph {
                        width: 1,
                        height: 8,
                        advance_x: 1,
                        left: 0,
                        top: 0,
                        data_offset: 0,
                        data_length: 1,
                    },
                    x,
                    y,
                    ascender: 8,
                    scale_num: 1,
                    scale_den: 1,
                    scale256: 256,
                    kind: 0,
                    two_bit: 0,
                    state: 1,
                    solid: 0,
                };
                (*plan).glyph(&d, &[bits], false, &t).unwrap();
            };
            draw(0, 16, header);
            for i in 0..rows {
                draw(i as i32, 200, 0xff);
            }
            // With 339 body glyphs the last three-byte slot in a slab holds only the first footer glyph.
            draw(0, 768, 0xff);
            draw(1, 769, 0xfe);
            let mut out = [0; 99];
            assert!(plan_columns(&*plan, 1, &mut out));
            xp_ui_plan_drop(plan);
            out
        }
    }
    let first = columns(0x80, 338);
    let changed = |header| {
        let next = columns(header, 339);
        (0..99).filter(|&i| first[i] != next[i]).collect::<Vec<_>>()
    };
    assert_eq!(changed(0x80), [25]);
    assert_eq!(changed(0x40), [2, 25]);
}

#[test]
fn only_standalone_lists_can_keep_a_prefix_at_capacity() {
    use core::ptr;
    use xp_ui::ffi::SceneView;

    let mut commands = [Command {
        kind: Kind::Fill as u8,
        rect: Rect {
            x: 0,
            y: 0,
            w: 8,
            h: 1,
        },
        ..Command::default()
    }; 100];
    commands[0] = Command {
        kind: Kind::Clear as u8,
        ..Command::default()
    };
    let callbacks = Recorder {
        preview: core::ptr::null_mut(),
        context: ptr::null_mut(),
        valid: None,
        resource: None,
    };
    for clear in [true, false] {
        if !clear {
            commands[0] = commands[1];
        }
        let scene = SceneView {
            commands: commands.as_ptr(),
            command_count: commands.len() as u16,
            text: ptr::null(),
            text_len: 0,
            interactions: ptr::null(),
            interaction_count: 0,
            generation: 17,
            refresh: 0,
            reserved: 0,
        };
        for allow in [false, true] {
            unsafe {
                let plan = xp_ui_plan_create(31, 19, 2048);
                let mut truncated = false;
                let ready = xp_ui_plan_scene(
                    plan,
                    &scene,
                    3,
                    Clip {
                        left: 0,
                        top: 0,
                        right: 31,
                        bottom: 19,
                    },
                    &callbacks,
                    allow.then_some(&mut truncated),
                );
                assert_eq!(ready, allow && clear);
                assert_eq!(truncated, ready);
                let mut bytes = [0x55; 95];
                assert_eq!(
                    xp_ui_plan_replay(&*plan, &target(&mut bytes, 0, 19, 3)),
                    ready
                );
                if ready {
                    assert_eq!(bytes[0], 0);
                    assert!(bytes[1..].iter().all(|&v| v == 0xff));
                } else {
                    assert_eq!(bytes, [0x55; 95]);
                }
                xp_ui_plan_drop(plan);
            }
        }
    }
}
