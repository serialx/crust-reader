// SAFETY(unsafe_code): The host fixture keeps the runtime and leaves static.
// Clip owns the pages during input. The returned selection owns the text
// borrowed by the in-memory store after Clip is dropped.
use super::*;
use crate::app::epub::{
    child::{SelectionPages, SELECTION_LOOKUP},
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
thread_local! {
    static ADVANCES: std::cell::RefCell<Vec<(usize, usize, u8)>> = const { std::cell::RefCell::new(Vec::new()) };
}
unsafe extern "C" fn advance(text: app_abi::Text, _: i32, style: u8, _: i8) -> i32 {
    ADVANCES.with_borrow_mut(|events| events.push((text.data.addr(), text.len, style)));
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

// Use the packed page as the bounds for checking the source strings, including
// their terminators. The measurement callback borrows only the visible bytes.
fn source(page: &PendingPage, element: u16, start: usize, text: &[u8]) -> usize {
    let line = page.borrow().line(element);
    let packed = line.packed_data().unwrap();
    let span = &packed[start..start + text.len()];
    assert_eq!(span, text);
    span.as_ptr().addr()
}

extern "C" fn unlock(_: *mut c_void) {}

fn clip_context() -> (&'static app_abi::Runtime, &'static app_abi::Resources) {
    static RT: OnceLock<app_abi::Runtime> = OnceLock::new();
    static RES: OnceLock<app_abi::Resources> = OnceLock::new();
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
    (rt, res)
}

#[test]
fn lookup_returns_to_cursor_without_an_anchor() {
    let (rt, res) = clip_context();
    for (anchor, cursor) in [(0, 1), (1, 0)] {
        for confirm in [false, true] {
            let mut pages = SelectionPages([Some(packed(false)), None, None]);
            let args = abi::XpEpubSelectionArgs {
                mode: SELECTION_LOOKUP,
                restore: 1,
                anchor,
                cursor,
                ..ARGS
            };
            let owner = Clip::try_new(rt, &LEAVES, &mut pages, args).unwrap();
            let target = ChildTarget::Clip(owner.pointer());
            unsafe {
                assert!(owner.enter(res));
                let release = |released| {
                    owner.input(
                        rt,
                        res,
                        Input {
                            released,
                            ..Default::default()
                        },
                        false,
                    )
                };
                if confirm {
                    // A fresh Confirm anchors the cursor. The next confirms just that word.
                    assert!(!release(CONFIRM));
                    assert!(target.take_result().is_none());
                    assert!(release(CONFIRM));
                    let Some(ReaderChildResult::Clip(Some(selected))) = target.take_result() else {
                        panic!("missing lookup");
                    };
                    let word = selected.wire();
                    assert_eq!(
                        (word.action, word.start_word, word.end_word),
                        (1, cursor, cursor)
                    );
                } else {
                    assert!(release(BACK));
                    assert!(matches!(
                        target.take_result(),
                        Some(ReaderChildResult::Clip(None))
                    ));
                }
            }
        }
    }
}

#[test]
fn touch_does_not_reopen_the_book_selection_after_lookup() {
    unsafe extern "C" fn touch(out: *mut abi::XpEpubInputFacts) {
        out.write(core::mem::zeroed());
        (*out).touch = 1;
    }
    const TOUCH: abi::XpEpubLeaves = abi::XpEpubLeaves {
        input_facts: touch,
        ..LEAVES
    };
    let (rt, res) = clip_context();
    let parent = EpubSession::try_new(b"", false, 0, &TOUCH, rt, res).unwrap();
    // These settings have no dictionary. Trying to reopen would post a notice.
    parent.dictionary_result(false, Some([0, 1]));
    assert!(parent.model(|s| s.dictionary_notice.is_none()));
}

#[test]
fn page_edge_result_survives_exit_and_cancel_does_not_reuse_it() {
    let (rt, res) = clip_context();
    let parent = EpubSession::try_new(b"", false, 0, &LEAVES, rt, res).unwrap();
    for cancel in [false, true, false] {
        let left = packed(false);
        let right = packed(true);
        let a = source(&left, 0, 26, b"one\0two-\0");
        let b = source(&right, 0, 26, b"last\0first\0");
        let mut pages = SelectionPages([Some(left), Some(right), None]);
        let owner = Clip::try_new(rt, &LEAVES, &mut pages, ARGS).unwrap();
        let target = ChildTarget::Clip(owner.pointer());
        unsafe {
            assert!(owner.enter(parent.resources));
            assert_eq!(
                ADVANCES.take(),
                [(a, 3, 0), (a + 4, 4, 0), (b, 4, 0), (b + 5, 5, 0)]
            );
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
                check_saved(result, result.text.bytes.bytes().unwrap(), true);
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
    packed_selection_keeps_skipped_words_and_display_text_out_of_the_result(rt, res);
    let mut empty = SelectionPages([Some(PendingPage::Reader(page())), None, None]);
    let owner = Clip::try_new(rt, &LEAVES, &mut empty, ARGS).unwrap();
    assert!(!unsafe { owner.enter(parent.resources) });
    assert!(ADVANCES.take().is_empty());
}

fn packed_selection_keeps_skipped_words_and_display_text_out_of_the_result(
    rt: &'static app_abi::Runtime,
    res: &app_abi::Resources,
) {
    let mut wire = [0; 1024];
    let mut builder = Builder::new(&mut wire).unwrap();
    let block = Record {
        kind: Kind::BlockStyle as u32,
        ..Default::default()
    };
    let first = PackedLine {
        text: b"one\0 \0two\0",
        offsets: &[0, 4, 6],
        positions: &[0, 12, 20],
        sources: &[0, 3, 3, 4, 4, 7],
        styles: &[0, 1, 2],
        paragraph_start: u16::MAX,
        block,
        boundaries: &[1, 0, 1],
        suffixes: &[4, 0, 4],
        ruby: &&[][..],
        display: Some(&&[b"ONE".as_slice(), b"", b"TWO"][..]),
        fonts: None,
    };
    builder.append(0, 0, Content::Line(&first)).unwrap();
    let last = PackedLine {
        text: b"end\0",
        offsets: &[0],
        positions: &[0],
        sources: &[8, 11],
        styles: &[3],
        paragraph_start: 0,
        block,
        boundaries: &[],
        suffixes: &[],
        ruby: &&[][..],
        display: None,
        fonts: None,
    };
    builder.append(0, 20, Content::Line(&last)).unwrap();
    let page = PendingPage::Reader(page_bytes(builder.finish().unwrap()));
    let a = source(&page, 0, 54, b"one\0 \0two\0");
    let b = source(&page, 1, 13, b"end\0");
    let mut pages = SelectionPages([Some(page), None, None]);
    let args = abi::XpEpubSelectionArgs {
        restore: 1,
        cursor: 2,
        ..ARGS
    };
    let owner = Clip::try_new(rt, &LEAVES, &mut pages, args).unwrap();
    unsafe {
        assert!(owner.enter(res));
        assert_eq!(ADVANCES.take(), [(a, 3, 0), (a + 6, 3, 2), (b, 3, 3)]);
        assert!(owner.input(
            rt,
            res,
            Input {
                released: CONFIRM,
                ..Default::default()
            },
            false
        ));
        let target = ChildTarget::Clip(owner.pointer());
        let Some(ReaderChildResult::Clip(Some(selection))) = target.take_result() else {
            panic!()
        };
        drop(owner);
        let result = selection.wire();
        check_saved(result, result.text.bytes.bytes().unwrap(), false);
        assert_eq!(result.text.bytes.bytes().unwrap(), b"one two\nend");
        assert_eq!(
            (result.start_offset, result.end_offset, result.word_count),
            (0, 11, 3)
        );
    }
}

fn check_saved(r: app_abi::XpAppClipResult, text: &[u8], across_pages: bool) {
    use crate::app::clippings::{io::*, record::Record, AddResult, Store};
    use std::{cell::RefCell, rc::Rc};
    #[derive(Clone, Default)]
    struct Sink(Rc<RefCell<Vec<u8>>>);
    impl File for Sink {
        fn write(&mut self, b: &[u8]) -> usize {
            self.0.borrow_mut().extend_from_slice(b);
            b.len()
        }
        fn position(&self) -> u32 {
            self.0.borrow().len() as u32
        }
        fn size(&self) -> u32 {
            self.position()
        }
        fn close(&mut self) {}
        fn flush(&mut self) {}
        fn name(&self, _: &mut [u8]) -> usize {
            unreachable!()
        }
        fn next(&mut self) -> Result<Option<Self>, DirectoryError> {
            unreachable!()
        }
        fn seek(&mut self, _: u32) -> bool {
            unreachable!()
        }
        fn seek_relative(&mut self, _: u32) -> bool {
            unreachable!()
        }
        fn read(&mut self, _: &mut [u8]) -> i32 {
            unreachable!()
        }
        fn available(&self) -> i32 {
            unreachable!()
        }
        fn truncate(&mut self, _: u32) -> bool {
            unreachable!()
        }
        fn is_directory(&self) -> bool {
            false
        }
    }
    impl Io for Sink {
        type File = Self;
        fn open(&self, path: &[u8], mode: Mode) -> Option<Self> {
            assert!(matches!(mode, Mode::Rewrite));
            assert!(path.ends_with(b".tmp"));
            Some(self.clone())
        }
        fn open_read(&self, _: &[u8]) -> Option<Self> {
            unreachable!()
        }
        fn exists(&self, _: &[u8]) -> bool {
            false
        }
        fn mkdir(&self, _: &[u8]) {}
        fn remove(&self, _: &[u8]) -> bool {
            unreachable!()
        }
        fn rename(&self, from: &[u8], to: &[u8]) -> bool {
            assert!(from.starts_with(to));
            true
        }
        fn path_hash(&self, _: &[u8]) -> u64 {
            12345
        }
        fn epoch_seconds(&self) -> i64 {
            1700000000
        }
        fn random(&self, b: &mut [u8]) {
            b.fill(7)
        }
    }
    let sink = Sink::default();
    let mut store = Store::<_, 1>::try_new(sink.clone()).unwrap();
    assert!(store.load(b"/sample.epub", b"Title", b"Author", b"epub"));
    let row = Record {
        start_offset: r.start_offset,
        end_offset: r.end_offset,
        start_word: r.start_word,
        end_word: r.end_word,
        word_count: r.word_count,
        start_page: r.start_page_offset as _,
        end_page: r.end_page_offset as _,
        ..Default::default()
    };
    assert_eq!(store.add(row, b"Chapter", text), AddResult::Added);

    // Frozen version 4 bytes for the two selections, with a fixed clock and ID.
    let mut expected = b"\x04\x01\0\x05\0\0\0Title\x06\0\0\0Author\x0c\0\0\0/sample.epub".to_vec();
    expected.extend_from_slice(if across_pages {
        &[0, 0, 0, 0, 1, 0, 1, 0, 0, 0, 1, 0, 3, 0, 255, 255]
    } else {
        &[0, 0, 0, 0, 0, 0, 1, 0, 0, 0, 2, 0, 3, 0, 255, 255]
    });
    expected.extend_from_slice(&[0, 241, 83, 101]);
    expected.resize(66, 0);
    expected.push(if across_pages { 12 } else { 11 });
    expected.resize(78, 0);
    expected.push(1);
    expected.resize(144, 0);
    expected.extend_from_slice(b"Chapter");
    expected.resize(192, 0);
    if across_pages {
        expected.extend_from_slice(b"\x0d\0one two\nfirst");
    } else {
        expected.extend_from_slice(b"\x0b\0one two\nend");
    }
    assert_eq!(*sink.0.borrow(), expected);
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
