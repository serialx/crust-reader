use super::*;
use crate::app::epub::{
    child::SelectionPages,
    children::{clip::Clip, ChildTarget, ReaderChildResult},
    page::Page as PendingPage,
    EpubSession,
};
use core::{ffi::c_void, ptr::NonNull};
use xp_core::section::{Kind, Record};
use xp_layout::page::builder::{Builder, Content, PackedLine};
use xp_ui::model::{Input, BACK, CONFIRM, SCREEN_RIGHT};

unsafe extern "C" fn open() -> *mut c_void {
    NonNull::<u8>::dangling().as_ptr().cast()
}
unsafe extern "C" fn close(_: *mut c_void) {
    NATIVE_DROPS.with(|v| v.set(v.get() + 1));
}
unsafe extern "C" fn inactive(_: *mut c_void) -> u8 {
    0
}
unsafe extern "C" fn settings(_: u8, out: *mut abi::XpEpubSettings) {
    out.write(core::mem::zeroed());
}
unsafe extern "C" fn font(f: i32, _: i32) -> i32 {
    f
}
unsafe extern "C" fn advance(_: app_abi::Text, _: i32, _: u8, _: i8) -> i32 {
    10
}
unsafe extern "C" fn geometry(out: *mut xp_ui::dictionary::selection::Layout) {
    out.write(Default::default());
    (*out).screen.w = 20;
}
unsafe extern "C" fn empty_log(_: u8, _: app_abi::Text, text: app_abi::Text) {
    assert_eq!(
        text.bytes().unwrap(),
        b"No selectable words on current page"
    );
}
const LEAVES: abi::XpEpubLeaves = abi::XpEpubLeaves {
    popup_open: open,
    popup_close: close,
    popup_active: inactive,
    selection_layout: geometry,
    font_ready: font,
    font_ascent: height,
    font_text_advance: advance,
    settings_snapshot: settings,
    log: empty_log,
    ..test_leaves::leaves()
};
const ARGS: abi::XpEpubSelectionArgs = abi::XpEpubSelectionArgs {
    left: 0,
    top: 0,
    x: -1,
    y: -1,
    mode: 0,
    restore: 0,
    anchor: 0,
    cursor: 0,
};

#[test]
fn failed_allocation_keeps_all_pages_pending_then_transfers_once() {
    let mut pages = SelectionPages(core::array::from_fn(|_| Some(PendingPage::Reader(page()))));
    let runtime = runtime();
    PAGE_DROPS.with(|v| v.set(0));
    NATIVE_DROPS.with(|v| v.set(0));
    fail_next_allocation();
    assert!(Clip::try_new(runtime, &LEAVES, &mut pages, ARGS).is_none());
    assert!(pages.0.iter().all(Option::is_some));
    assert_eq!(PAGE_DROPS.with(Cell::get), 0);
    assert_eq!(NATIVE_DROPS.with(Cell::get), 1);
    let owner = Clip::try_new(runtime, &LEAVES, &mut pages, ARGS).unwrap();
    assert!(pages.0.iter().all(Option::is_none));
    drop(pages);
    assert_eq!(PAGE_DROPS.with(Cell::get), 0);
    drop(owner);
    assert_eq!(PAGE_DROPS.with(Cell::get), 3);
    assert_eq!(NATIVE_DROPS.with(Cell::get), 2);
}

fn packed(rtl: bool) -> PendingPage {
    let mut bytes = [0; 1024];
    let mut builder = Builder::new(&mut bytes).unwrap();
    let mut block = Record {
        kind: Kind::BlockStyle as u32,
        ..Default::default()
    };
    block.values[12] = rtl.into();
    let line = PackedLine {
        text: if rtl {
            b"last\0first\0"
        } else {
            b"one\0two-\0"
        },
        offsets: if rtl { &[0, 5] } else { &[0, 4] },
        positions: &[0, 20],
        sources: if rtl { &[13, 17, 7, 12] } else { &[0, 3, 4, 7] },
        styles: if rtl { &[0, 0] } else { &[0, 128] },
        paragraph_start: if rtl { 1 } else { u16::MAX },
        block,
        boundaries: &[],
        suffixes: &[],
        ruby: &&[][..],
        display: None,
        fonts: None,
    };
    builder.append(0, 0, Content::Line(&line)).unwrap();
    PendingPage::Reader(page_bytes(builder.finish().unwrap()))
}
#[test]
fn page_edge_result_survives_exit_and_cancel_does_not_reuse_it() {
    static RT: OnceLock<app_abi::Runtime> = OnceLock::new();
    static RES: OnceLock<app_abi::Resources> = OnceLock::new();
    unsafe extern "C" fn unlock(_: *mut c_void) {}
    let rt = RT.get_or_init(|| app_abi::Runtime {
        model_lock: lock,
        model_unlock: lock,
        render_try_lock: open,
        render_unlock: unlock,
        ..test_resources::runtime()
    });
    let res = RES.get_or_init(|| app_abi::Resources {
        line_height: height,
        ..test_resources::resources()
    });
    let parent = EpubSession::try_new(b"", false, 0, &LEAVES, rt, res).unwrap();
    for cancel in [false, true, false] {
        let mut pages = SelectionPages([Some(packed(false)), Some(packed(true)), None]);
        let owner = Clip::try_new(rt, &LEAVES, &mut pages, ARGS).unwrap();
        let target = ChildTarget::Clip(owner.pointer());
        unsafe {
            assert!(owner.enter(parent.resources));
            let send = |pressed, released| {
                owner.input(
                    rt,
                    res,
                    Input {
                        pressed,
                        released,
                        ..Default::default()
                    },
                    false,
                )
            };
            assert!(!send(0, CONFIRM));
            assert!(!send(SCREEN_RIGHT, 0));
            assert!(!send(SCREEN_RIGHT, 0));
            if cancel {
                assert!(!send(0, BACK));
                assert!(send(0, BACK));
            } else {
                assert!(send(0, CONFIRM));
            }
            let Some(ReaderChildResult::Clip(result)) = target.take_result() else {
                panic!()
            };
            assert!(target.take_result().is_none());
            drop(owner);
            assert_eq!(result.is_none(), cancel);
            if let Some(selected) = result {
                let result = selected.wire();
                assert_eq!(result.text.bytes.bytes().unwrap(), b"one two\nfirst");
                assert_eq!(
                    (
                        result.start_page_offset,
                        result.end_page_offset,
                        result.start_word,
                        result.end_word,
                        result.word_count
                    ),
                    (0, 1, 0, 1, 3)
                );
                assert_eq!((result.start_offset, result.end_offset), (0, 12));
            }
        }
    }
    let mut empty = SelectionPages([Some(PendingPage::Reader(page())), None, None]);
    let owner = Clip::try_new(rt, &LEAVES, &mut empty, ARGS).unwrap();
    assert!(!unsafe { owner.enter(parent.resources) });
}

#[test]
fn definition_borrows_three_pages_restores_both_handles_and_releases_before_lookup() {
    use crate::app::epub::children::{
        definition_owned::DefinitionOwner,
        definition_physical::{PayloadStorage, SelectionPosition},
        definition_session_tests::physical,
    };
    let _serial = crate::app::dialog_tests::APP_LOCK.lock().unwrap();
    unsafe extern "C" fn now() -> u32 {
        0
    }
    unsafe extern "C" fn bytes(p: *const PayloadStorage, page: i32) -> app_abi::Text {
        assert!((4..=6).contains(&page));
        let pages = &*((*p).words[1] as *const [PendingPage; 3]);
        app_abi::Text::from_bytes(pages[(page - 4) as usize].borrow().arena())
    }
    unsafe extern "C" fn fill(_: *mut c_void, _: *mut u8, _: u32) -> u8 {
        1
    }
    unsafe extern "C" fn unlock(_: *mut c_void) {}
    static RT: OnceLock<app_abi::Runtime> = OnceLock::new();
    let rt = RT.get_or_init(|| app_abi::Runtime {
        now_ms: now,
        render_lock: open,
        render_try_lock: open,
        render_unlock: unlock,
        ..*runtime()
    });
    let res = app_abi::Resources {
        line_height: height,
        ..test_resources::resources()
    };
    unsafe extern "C" fn low(out: *mut abi::XpEpubHeap) {
        (*out).free_bytes =
            8192 + 6 * core::mem::size_of::<xp_ui::dictionary::selection::Word>() as u32 - 1;
        (*out).largest_block = 8192;
    }
    unsafe extern "C" fn refused(_: u8, tag: app_abi::Text, message: app_abi::Text) {
        assert_eq!(tag.bytes().unwrap(), b"DICT");
        assert!(message
            .bytes()
            .unwrap()
            .starts_with(b"Low heap for selection"));
        call("refused");
    }
    const IO: abi::XpEpubLeaves = {
        let mut l = LEAVES;
        let mut p = physical();
        p.page_bytes = bytes;
        l.child_selection_physical.definition = p;
        l
    };
    let parent = unsafe {
        DefinitionOwner::try_plain(
            rt,
            &IO.child_selection_physical.definition,
            app_abi::Text::from_bytes(b"title"),
            0,
            fill,
            core::ptr::null_mut(),
        )
    }
    .unwrap();
    let pages = [packed(false), packed(true), packed(false)];
    PAGE_DROPS.with(|n| n.set(0));
    parent.model.with(|m| m.styled = true);
    unsafe {
        (*parent.payload.get()).words[1] = core::ptr::from_ref(&pages) as usize;
        let nav = parent.navigation.get();
        (*nav).selection_page = 4;
        (*nav).selection = SelectionPosition {
            start_page: 1,
            end_page: 2,
            start_word: 1,
            end_word: 0,
            valid: 1,
            ..Default::default()
        };
        const LOW: abi::XpEpubLeaves = {
            let mut l = IO;
            l.child_selection_physical.definition.heap = low;
            l.log = refused;
            l
        };
        CALLS.with(|v| v.borrow_mut().clear());
        let refused = parent
            .selection(rt, &LOW, app_abi::FontOwner::NONE, -1, -1)
            .unwrap();
        assert!(refused.enter(&res));
        assert!(refused.input(rt, &res, Input::default(), false));
        assert!(matches!(
            ChildTarget::Clip(refused.pointer()).take_result(),
            Some(ReaderChildResult::Clip(None))
        ));
        drop(refused);
        parent.selection_result(rt, &LOW, None);
        CALLS.with(|v| assert_eq!(&*v.borrow(), &["refused"]));
        let select = || parent.selection(rt, &IO, app_abi::FontOwner::NONE, -1, -1);
        fail_next_allocation();
        assert!(select().is_none());
        let child = select().unwrap();
        assert!(child.enter(&res));
        assert!(child.input(
            rt,
            &res,
            Input {
                released: CONFIRM,
                ..Default::default()
            },
            false
        ));
        let Some(ReaderChildResult::Clip(Some(selected))) =
            ChildTarget::Clip(child.pointer()).take_result()
        else {
            panic!()
        };
        drop(child);
        let value = selected.wire();
        assert_eq!(
            (
                value.start_page_offset,
                value.end_page_offset,
                value.start_word,
                value.end_word
            ),
            (1, 2, 1, 0)
        );
        parent.selection_result(rt, &IO, Some(&value));
        assert_eq!(parent.model.with(|m| m.state.page), 6);
        assert_eq!((*nav).pending.view().bytes(), value.text.bytes.bytes());
        assert_eq!(PAGE_DROPS.with(Cell::get), 0);
    }
    drop(parent);
    drop(pages);
    assert_eq!(PAGE_DROPS.with(Cell::get), 3);
}
