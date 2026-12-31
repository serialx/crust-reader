use crate::{
    abi, owned::Qr, owner_tests, physical::Physical, resources::Text, test_resources, tests,
};
use core::ffi::c_void;
use std::{cell::RefCell, sync::OnceLock};
use xp_core::i18n::ids::*;
use xp_ui::{
    ffi::{Paint, SceneView},
    reader_chrome::list,
    scene::{Kind, Rect},
    utility,
};

#[derive(Default)]
struct Record {
    payload: usize,
    calls: Vec<&'static str>,
    fail: bool,
    fail_encode: bool,
    orientation: u8,
    pixels: Vec<u8>,
    bounds: Rect,
    encoded: Vec<u8>,
}
thread_local! { static RECORD: RefCell<Record> = RefCell::default(); }
unsafe extern "C" fn translate(key: u16) -> abi::Text {
    abi::Text::from_terminated(match key {
        STR_DISPLAY_QR => b"Display QR code\0",
        STR_BACK => b"Back\0",
        _ => panic!("unexpected key"),
    })
}
unsafe extern "C" fn header(_: Rect, title: abi::Text, list: u8) {
    assert_eq!(list, 0);
    assert_eq!(title.bytes().unwrap(), b"Display QR code");
    RECORD.with(|r| r.borrow_mut().calls.push("header"));
}
unsafe extern "C" fn footer(clip: Rect, labels: *const abi::Text) {
    assert_eq!(clip.w, 480);
    assert_eq!((*labels).bytes().unwrap(), b"Back");
    for i in 1..4 {
        assert!((*labels.add(i)).bytes().unwrap().is_empty());
    }
    RECORD.with(|r| r.borrow_mut().calls.push("footer"));
}
fn expected_grid() -> [u8; 137] {
    let code = xp_core::assets::qr::Version::new(4).unwrap();
    let mut bits = [0; 137];
    code.encode(b"owned payload", &mut bits, &mut vec![0; code.scratch()])
        .unwrap();
    bits
}
unsafe extern "C" fn qr(payload: abi::Text, version: u8, bitmap: *mut u8, bytes: usize) -> bool {
    RECORD.with(|r| {
        let mut r = r.borrow_mut();
        assert_eq!(payload.data.addr(), r.payload);
        assert_eq!(payload.bytes().unwrap(), b"owned payload");
        assert_eq!((version, bytes), (4, 137));
        if bitmap.is_null() {
            r.calls.push("bitmap failed");
            return false;
        }
        r.calls.push("qr");
        if r.fail_encode {
            return false;
        }
        r.encoded = core::slice::from_raw_parts(bitmap, bytes).to_vec();
        true
    })
}
unsafe extern "C" fn refresh(_: u8) {
    RECORD.with(|r| r.borrow_mut().calls.push("refresh"));
}
unsafe extern "C" fn paint(scene: *const SceneView, paint: *const Paint) -> u8 {
    if RECORD.with(|r| r.borrow().fail) {
        return 0;
    }
    use xp_core::glyph::{Clip, GlyphTarget};
    let orientation = RECORD.with(|r| r.borrow().orientation);
    let (width, height) = if orientation % 2 == 0 {
        (800, 480)
    } else {
        (480, 800)
    };
    let mut pixels = vec![0xff; 480 * 800 / 8];
    let target = GlyphTarget {
        buffer: pixels.as_mut_ptr(),
        buffer_len: pixels.len() as u32,
        width,
        height,
        stride: width / 8,
        origin_y: 0,
        rows: height,
        clip: Clip {
            left: 0,
            top: 0,
            right: 480,
            bottom: 800,
        },
        orientation,
        plane: 0,
        absolute: 0,
        strip: 0,
        scanning: 0,
    };
    let scene = &*scene;
    let paint = &*paint;
    assert_eq!(scene.command_count, 4);
    for command in core::slice::from_raw_parts(scene.commands, 4) {
        if command.kind == Kind::Bitmap as u8 {
            assert_eq!(
                paint.resource_valid.unwrap()(paint.context, command.resource, 1),
                1
            );
            assert_eq!(
                paint.resource_valid.unwrap()(paint.context, command.resource, 2),
                0
            );
            if command.resource == utility::QR {
                RECORD.with(|r| r.borrow_mut().bounds = command.rect);
            }
            paint.resource.unwrap()(
                paint.context,
                &target,
                command,
                Rect {
                    w: 480,
                    h: 800,
                    ..Default::default()
                },
            );
        }
    }
    RECORD.with(|r| r.borrow_mut().pixels = pixels);
    1
}
unsafe extern "C" fn list_theme(
    _: *mut list::Theme,
    _: *mut xp_ui::reader_chrome::runtime::ThemeFacts,
    _: u8,
) {
    panic!("unused")
}
unsafe extern "C" fn icon(_: u32, _: Rect, _: Rect) {
    panic!("unused")
}
unsafe extern "C" fn clear() {
    panic!("unused")
}
unsafe extern "C" fn prewarm(
    _: i32,
    _: *const c_void,
    _: unsafe extern "C" fn(*const c_void, u32) -> abi::Text,
    _: u32,
) {
    panic!("unused")
}
fn physical() -> Physical {
    Physical {
        list_theme,
        header,
        utility_footer: footer,
        qr: Some(qr),
        toolbar_icon: icon,
        clear_fonts: clear,
        prewarm_rows: prewarm,
    }
}
fn services() -> &'static abi::Resources {
    static SERVICES: OnceLock<abi::Resources> = OnceLock::new();
    SERVICES.get_or_init(|| abi::Resources {
        translate,
        paint_scene: paint,
        refresh,
        buffer_allocate: tests::allocate,
        buffer_release: tests::release,
        ..test_resources::resources()
    })
}
fn geometry() -> utility::Layout {
    utility::Layout {
        screen: Rect {
            w: 480,
            h: 800,
            ..Default::default()
        },
        top_padding: 8,
        header_height: 40,
        spacing: 8,
        ..Default::default()
    }
}
fn render(owner: &Qr) -> Result<u16, xp_ui::scene::Error> {
    // SAFETY: Each test owns its frame on this thread. The callbacks return
    // before the next input, draw or destruction of the owner.
    unsafe { owner.render(services(), &physical(), |out| *out = geometry()) }
}

#[test]
fn qr_borrows_moved_payload_and_reuses_only_four_commands() {
    tests::reset(0);
    let owner = Qr::try_new(
        owner_tests::runtime(),
        Text::copy(b"owned payload").unwrap(),
    )
    .unwrap();
    RECORD.with(|r| {
        *r.borrow_mut() = Record {
            payload: owner.payload.bytes().as_ptr().addr(),
            ..Default::default()
        }
    });
    for _ in 0..2 {
        assert_eq!(render(&owner).unwrap(), 4);
    }
    RECORD.with(|r| {
        assert_eq!(
            r.borrow().calls,
            ["header", "qr", "footer", "refresh", "header", "qr", "footer", "refresh"]
        )
    });
    drop(owner);
    assert_eq!(
        tests::allocation_events(),
        [
            (true, 128),
            (true, 137),
            (true, 359),
            (false, 359),
            (false, 137),
            (true, 137),
            (true, 359),
            (false, 359),
            (false, 137),
            (false, 128)
        ]
    );
}
#[test]
fn qr_allocation_and_paint_failure_do_not_refresh_or_copy_payload() {
    tests::reset(1);
    let owner = Qr::try_new(
        owner_tests::runtime(),
        Text::copy(b"owned payload").unwrap(),
    )
    .unwrap();
    RECORD.with(|r| {
        *r.borrow_mut() = Record {
            payload: owner.payload.bytes().as_ptr().addr(),
            fail: true,
            ..Default::default()
        }
    });
    assert!(render(&owner).is_err());
    assert!(render(&owner).is_err());
    RECORD.with(|r| assert!(r.borrow().calls.is_empty()));
    drop(owner);
    assert_eq!(
        tests::allocation_events(),
        [(true, 128), (true, 128), (false, 128)]
    );
}

#[test]
fn failed_qr_paint_suppresses_old_release_after_recovery() {
    use xp_ui::model::{EffectKind, Input, BACK, CONFIRM, TOUCH_HELD, TOUCH_RELEASED};
    tests::reset(0);
    let owner = Qr::try_new(
        owner_tests::runtime(),
        Text::copy(b"owned payload").unwrap(),
    )
    .unwrap();
    RECORD.with(|r| {
        *r.borrow_mut() = Record {
            payload: owner.payload.bytes().as_ptr().addr(),
            fail: true,
            ..Default::default()
        }
    });
    assert!(render(&owner).is_err());
    assert!(
        owner
            .input(Input {
                held: CONFIRM,
                touch_flags: TOUCH_HELD,
                ..Default::default()
            })
            .retry
    );
    assert_eq!(
        owner
            .input(Input {
                released: BACK,
                ..Default::default()
            })
            .effect
            .kind,
        EffectKind::Cancel as u8
    );
    owner.input(Input {
        held: CONFIRM,
        touch_flags: TOUCH_HELD,
        ..Default::default()
    });
    RECORD.with(|r| r.borrow_mut().fail = false);
    assert!(render(&owner).is_ok());
    assert_eq!(
        owner
            .input(Input {
                released: CONFIRM,
                touch_flags: TOUCH_RELEASED,
                ..Default::default()
            })
            .effect
            .kind,
        EffectKind::None as u8
    );
    assert_eq!(
        owner
            .input(Input {
                released: CONFIRM,
                ..Default::default()
            })
            .effect
            .kind,
        EffectKind::Cancel as u8
    );
}

#[test]
fn qr_grid_and_background_match_in_every_orientation() {
    for orientation in 0..4 {
        tests::reset(0);
        let owner = Qr::try_new(
            owner_tests::runtime(),
            Text::copy(b"owned payload").unwrap(),
        )
        .unwrap();
        RECORD.with(|r| {
            *r.borrow_mut() = Record {
                orientation,
                payload: owner.payload.bytes().as_ptr().addr(),
                ..Default::default()
            }
        });
        render(&owner).unwrap();
        RECORD.with(|r| {
            let r = r.borrow();
            let rect = r.bounds;
            let side = rect.w.min(rect.h) / 33;
            assert!(side > 0);
            let left = rect.x + (rect.w - 33 * side) / 2;
            let top = rect.y + (rect.h - 33 * side) / 2;
            let mut expected = vec![0xff; r.pixels.len()];
            let grid = expected_grid();
            assert_eq!(r.encoded, grid);
            for bit in (0..33 * 33).filter(|bit| grid[bit / 8] & (0x80 >> (bit % 8)) != 0) {
                let x0 = left + (bit % 33) as i16 * side;
                let y0 = top + (bit / 33) as i16 * side;
                for y in y0..y0 + side {
                    for x in x0..x0 + side {
                        let (x, y) = (x as usize, y as usize);
                        let offset = match orientation {
                            0 => (479 - x) * 800 + y,
                            1 => (799 - y) * 480 + 479 - x,
                            2 => x * 800 + 799 - y,
                            _ => y * 480 + x,
                        };
                        expected[offset / 8] &= !(0x80 >> (offset % 8));
                    }
                }
            }
            assert!(r.pixels == expected, "orientation {orientation}");
        });
    }
}

#[test]
fn bitmap_or_encoder_failure_keeps_the_background_and_refresh() {
    for fail_encode in [false, true] {
        tests::reset(if fail_encode { 0 } else { 2 });
        let owner = Qr::try_new(
            owner_tests::runtime(),
            Text::copy(b"owned payload").unwrap(),
        )
        .unwrap();
        RECORD.with(|r| {
            *r.borrow_mut() = Record {
                fail_encode,
                payload: owner.payload.bytes().as_ptr().addr(),
                ..Default::default()
            }
        });
        render(&owner).unwrap();
        RECORD.with(|r| {
            let r = r.borrow();
            assert!(r.pixels.iter().all(|&byte| byte == 0xff));
            assert_eq!(
                r.calls,
                [
                    "header",
                    if fail_encode { "qr" } else { "bitmap failed" },
                    "footer",
                    "refresh"
                ]
            );
        });
        drop(owner);
        let mut events = vec![(true, 128), (true, 137)];
        if fail_encode {
            events.extend([(true, 359), (false, 359), (false, 137)]);
        }
        events.push((false, 128));
        assert_eq!(tests::allocation_events(), events);
    }
}
