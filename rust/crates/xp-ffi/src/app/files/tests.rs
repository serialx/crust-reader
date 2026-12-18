use super::presentation::{Action, Metrics, Popup, View};
use super::*;
use crate::app::home_test_allocator::Probe;
use core::{
    alloc::Layout as Allocation,
    cell::{Cell, RefCell},
};
use std::{collections::BTreeSet, rc::Rc};
use xp_ui::{
    home::file_view::{Feedback, Layout},
    scene::{Command, Error, Rect},
};

#[derive(Default)]
struct Card {
    tree: RefCell<BTreeSet<String>>,
    calls: RefCell<Vec<String>>,
    failure: RefCell<String>,
    interrupt: Cell<Option<usize>>,
    hidden: Cell<bool>,
    refuse_chunk: Cell<Option<Rc<Probe>>>,
    refuse_index: Cell<Option<Rc<Probe>>>,
}
fn text(bytes: &[u8]) -> &str {
    core::str::from_utf8(bytes).unwrap()
}
impl Card {
    fn new(paths: &[&str]) -> Rc<Self> {
        let card = Rc::new(Self::default());
        card.tree
            .borrow_mut()
            .extend(paths.iter().chain([&"/"]).map(|s| s.to_string()));
        card
    }
    fn record(&self, op: String) -> bool {
        let ok = op != *self.failure.borrow();
        self.calls.borrow_mut().push(op);
        ok
    }
    fn fail(&self, op: &str) {
        *self.failure.borrow_mut() = op.into();
    }
    fn take(&self) -> Vec<String> {
        self.calls.take()
    }
    fn erase(&self, op: &str, path: &[u8]) -> bool {
        let name = text(path);
        self.record(format!("{op} {name}")) && self.tree.borrow_mut().remove(name)
    }
}
struct Handle {
    card: Rc<Card>,
    path: String,
    children: Vec<String>,
    at: usize,
    error: bool,
}

impl Drop for Handle {
    fn drop(&mut self) {
        self.card.record(format!("close {}", self.path));
        if self.at != 0 {
            if let Some(probe) = self.card.refuse_index.take() {
                probe.fail_next();
            }
        }
    }
}
impl File for Handle {
    fn directory(&self) -> bool {
        self.path.ends_with('/')
    }
    fn rewind(&mut self) {
        self.card.record(format!("rewind {}", self.path));
        self.at = 0;
    }
    fn position(&self) -> usize {
        self.card.record(format!("position {}", self.at));
        self.at
    }
    fn next(&mut self) -> Option<Self> {
        self.card.record(format!("next {}", self.at));
        let i = self.at;
        self.at += 1;
        if self.card.interrupt.get() == Some(i) {
            self.error = true;
            self.card.interrupt.set(None);
            return None;
        }
        let path = self.children.get(i)?.clone();
        Some(Self {
            card: self.card.clone(),
            path,
            children: Vec::new(),
            at: 0,
            error: false,
        })
    }
    fn seek(&mut self, n: usize) -> bool {
        self.at = n;
        self.card.record(format!("seek {n}"))
    }
    fn read_error(&self) -> bool {
        self.card.record("error?".into());
        self.error
    }
    fn name(&self, buffer: &mut Scratch) -> usize {
        let name = self.path.trim_end_matches('/').rsplit('/').next().unwrap();
        let len = name.len();
        buffer[..len].copy_from_slice(name.as_bytes());
        buffer[len] = 0;
        len
    }
}
impl Storage for Rc<Card> {
    type Handle = Handle;
    fn open(&self, path: &[u8]) -> Option<Handle> {
        let raw = text(path);
        if !self.record(format!("open {raw}")) {
            return None;
        }
        let tree = self.tree.borrow();
        let path = if tree.contains(raw) {
            raw.to_string()
        } else {
            format!("{raw}/")
        };
        if !tree.contains(&path) {
            return None;
        }
        let children = tree
            .iter()
            .filter(|p| {
                p.strip_prefix(&path)
                    .is_some_and(|s| !s.is_empty() && !s.trim_end_matches('/').contains('/'))
            })
            .cloned()
            .collect();
        Some(Handle {
            card: self.clone(),
            path,
            children,
            at: 0,
            error: false,
        })
    }
    fn sort(&self, names: &mut [storage::Name<'_>]) {
        names.sort_unstable_by(|a, b| {
            let key = |s: &[u8]| !s.ends_with(b"/");
            key(a.bytes())
                .cmp(&key(b.bytes()))
                .then_with(|| a.bytes().cmp(b.bytes()))
        });
    }
    fn show_hidden(&self) -> bool {
        if let Some(probe) = self.refuse_chunk.take() {
            probe.fail_next();
        }
        self.hidden.get()
    }
    fn exists(&self, path: &[u8]) -> bool {
        self.record(format!("exists {}", text(path)));
        self.tree.borrow().contains(text(path))
    }
    fn remove(&self, path: &[u8]) -> bool {
        self.erase("remove", path)
    }
    fn remove_tree(&self, path: &[u8]) -> bool {
        self.erase("cache", path)
    }
    fn cache_path(&self, path: &[u8]) -> Option<Text> {
        self.record(format!("lookup {}", text(path)));
        Text::copy(format!("{}.cache", text(path)).as_bytes()).ok()
    }
    fn rmdir(&self, path: &[u8]) -> bool {
        let path = text(path);
        self.record(format!("rmdir {path}"))
            && self
                .tree
                .borrow_mut()
                .remove(&format!("{}/", path.trim_end_matches('/')))
    }
    fn sleep_image_changed(&self, path: &[u8]) {
        self.record(format!("sleep {}", text(path)));
    }
    fn delete_clippings(&self, path: &[u8]) -> bool {
        self.record(format!("clip epub {}", text(path)))
    }
    fn move_book(&self, old: &[u8], new: &[u8]) -> bool {
        self.record(format!("move {} {}", text(old), text(new)))
            && self.tree.borrow_mut().remove(text(old))
            && self.tree.borrow_mut().insert(text(new).into())
    }
}
type Visit = Session<u32>;
fn enter(card: &Rc<Card>, launch: Launch<'_>) -> Box<Visit> {
    let mut visit = Visit::launch(launch, Some).unwrap();
    visit.enter(card);
    visit
}
fn release(visit: &mut Visit, card: &Rc<Card>, button: u32) -> Route {
    let update = visit.update(
        Input {
            released: button,
            ..Input::default()
        },
        false,
        false,
        false,
        (0, 0),
    );
    visit
        .dispatch(card, &mut Options::default(), update.effect)
        .unwrap()
}

#[test]
fn allocation_boundaries() {
    let probe = Probe::new(Allocation::new::<Visit>());
    probe.fail_next();
    assert!(Visit::launch(Launch::Books(b""), Some).is_none());
    probe.fail_next();
    assert!(std::panic::catch_unwind(|| Visit::launch(Launch::PickFirmware, Some)).is_err());
    for launch in [Launch::Books(b"/"), Launch::PickFirmware] {
        let owner = Visit::launch(launch, |visit| {
            probe.fail_next();
            unsafe { allocate(|p: *mut Box<Visit>| p.write(visit)) }
        });
        assert!(owner.is_none());
    }
    assert_eq!(probe.counts(), (4, 2, 2, 0, 4));
    let card = Card::new(&[]);
    let mut visit = Visit::launch(Launch::Books(b""), Some).unwrap();
    probe.fail_next();
    visit.enter(&card);
    assert!(card.take().is_empty());
    drop(visit);
}

#[test]
fn retry_at_interrupted_cursor_once_and_return_partial_scan_on_seek_failure() {
    for refused in [false, true] {
        let card = Card::new(&["/a.txt", "/b.md"]);
        card.interrupt.set(Some(1));
        if refused {
            card.fail("seek 1");
        }
        let visit = enter(&card, Launch::Books(b"/"));
        let mut calls = vec![
            "open /",
            "open /",
            "rewind /",
            "position 0",
            "next 0",
            "close /a.txt",
            "position 1",
            "next 1",
            "error?",
            "seek 1",
        ];
        if !refused {
            calls.extend([
                "position 1",
                "next 1",
                "close /b.md",
                "position 2",
                "next 2",
            ]);
        }
        calls.extend(["close /", "close /"]);
        assert_eq!(card.take(), calls);
        assert_eq!(visit.rows.len(), if refused { 1 } else { 2 });
    }
}

#[test]
fn folder_selection_filters_and_picker_return() {
    let card = Card::new(&[
        "/Z/",
        "/Z/empty/",
        "/Z/book.EPUB",
        "/Z/bad.BIN",
        "/Z/.hidden.bin",
        "/System Volume Information/",
        "/A/",
        "/a.jpg",
        "/b.XTCH",
        "/c.zip",
    ]);
    let mut path = b"/Z/book.EPUB".to_vec();
    let mut files = Visit::launch(Launch::Books(&path), Some).unwrap();
    path.fill(0);
    files.enter(&card);
    assert_eq!(files.state.list.selected, 1);
    let Route::Read(book) = release(&mut files, &card, model::CONFIRM) else {
        panic!()
    };
    assert_eq!(book.bytes(), b"/Z/book.EPUB");
    assert!(matches!(
        release(&mut files, &card, model::BACK),
        Route::Refresh
    ));
    assert_eq!(files.rows.len(), 4);
    assert_eq!(files.selected().unwrap(), b"Z/");
    assert!(matches!(
        release(&mut files, &card, model::BACK),
        Route::Home
    ));
    let mut pick = enter(&card, Launch::PickFirmware);
    assert_eq!(pick.rows.len(), 2);
    pick.state.list.selected = 1;
    for path in [b"/Z".as_slice(), b"/Z/empty"] {
        assert!(matches!(
            release(&mut pick, &card, model::CONFIRM),
            Route::Refresh
        ));
        assert_eq!(pick.path(), path);
    }
    assert_eq!(pick.rows.len(), 0);
    assert!(matches!(
        release(&mut pick, &card, model::CONFIRM),
        Route::Stay
    ));
    card.hidden.set(true);
    release(&mut pick, &card, model::BACK);
    assert_eq!(pick.rows.len(), 3);
    pick.state.list.selected = 2;
    let Route::Firmware(Some(path)) = release(&mut pick, &card, model::CONFIRM) else {
        panic!()
    };
    assert_eq!(path.bytes(), b"/Z/bad.BIN");
    assert!(pick.start_child(Action::Delete, |_| panic!()).is_none());
    release(&mut pick, &card, model::BACK);
    assert!(matches!(
        release(&mut pick, &card, model::BACK),
        Route::Firmware(None)
    ));
    assert_eq!(enter(&card, Launch::Books(b"/gone")).path(), b"/");
}

const SOURCE: &str = "/책/cafe\u{301}.epub";
fn book() -> (Rc<Card>, Box<Visit>) {
    let card = Card::new(&["/책/", SOURCE, "/책/0.epub"]);
    let visit = enter(&card, Launch::Books(SOURCE.as_bytes()));
    card.take();
    (card, visit)
}
fn child(visit: &mut Visit, action: Action, accepted: bool) {
    let started = visit.start_child(action, |request| {
        match request {
            Child::Keyboard { initial, maximum } => {
                assert_eq!(initial, "café".as_bytes());
                assert_eq!(maximum, 494);
            }
            Child::Confirm { subject } => assert_eq!(subject, "café.epub".as_bytes()),
        }
        accepted
    });
    assert_eq!(started.is_some(), accepted);
}
#[test]
fn no_io_for_cancel_refusal_invalid_unchanged_or_duplicate_result() {
    let (card, mut visit) = book();
    for action in [Action::Rename, Action::Delete] {
        child(&mut visit, action, false);
        assert!(visit.pending.is_none());
        child(&mut visit, action, true);
        if action == Action::Delete {
            assert!(visit.keyboard_returned(&card, Some(b"x")).is_none());
            assert!(visit
                .dialog_returned(&card, Some(dialog::Result::Cancelled))
                .is_none());
            assert!(visit
                .dialog_returned(&card, Some(dialog::Result::Confirmed))
                .is_none());
        } else {
            assert!(visit.keyboard_returned(&card, None).is_none());
            assert!(visit.keyboard_returned(&card, Some(b"x")).is_none());
        }
    }
    for stem in ["", "a/b", "a\\b", "café", &"a".repeat(495)] {
        child(&mut visit, Action::Rename, true);
        assert!(visit
            .keyboard_returned(&card, Some(stem.as_bytes()))
            .is_none());
    }
    assert!(card.take().is_empty());
}

#[test]
fn move_uses_raw_source_and_reloads_only_after_invalidation() {
    for (stem, collision, fail) in [
        ("가", true, false),
        ("가", false, true),
        ("가", false, false),
        (&format!("{}책", "a".repeat(491)), false, false),
    ] {
        let (card, mut visit) = book();
        let target = format!("/책/{stem}.epub");
        let operation = format!("move {SOURCE} {target}");
        if collision {
            card.tree.borrow_mut().insert(target.clone());
        }
        if fail {
            card.fail(&operation);
        }
        child(&mut visit, Action::Rename, true);
        visit.state.list.selected = 0;
        let reload = visit.keyboard_returned(&card, Some(stem.as_bytes()));
        let mut calls = vec![format!("exists {target}")];
        if !collision {
            calls.push(operation);
        }
        if !collision && !fail {
            calls.push(format!("sleep {target}"));
        }
        assert_eq!(card.take(), calls);
        assert_eq!(card.tree.borrow().contains(SOURCE), collision || fail);
        if collision || fail {
            assert!(reload.is_none());
            continue;
        }
        visit.apply(&card, reload.unwrap());
        assert_eq!(visit.selected().unwrap(), format!("{stem}.epub").as_bytes());
        assert_eq!(card.take()[0], "open /책");
    }
}

#[test]
fn partial_delete_stops_at_first_fatal_failure() {
    let cache = format!("{SOURCE}.cache");
    let trace = [
        format!("open {SOURCE}"),
        format!("close {SOURCE}"),
        format!("lookup {SOURCE}"),
        format!("remove {SOURCE}"),
        format!("sleep {SOURCE}"),
        format!("exists {cache}"),
        format!("cache {cache}"),
        format!("clip epub {SOURCE}"),
    ];
    for (failure, last, book_left, cache_left, refresh) in [
        (Some(0), 0, true, true, false),
        (Some(3), 3, true, true, false),
        (Some(6), 7, false, true, true),
        (Some(7), 7, false, false, false),
        (None, 7, false, false, true),
    ] {
        let (card, mut visit) = book();
        card.tree.borrow_mut().insert(cache.clone());
        if let Some(i) = failure {
            card.fail(&trace[i]);
        }
        child(&mut visit, Action::Delete, true);
        let result = visit.dialog_returned(&card, Some(dialog::Result::Confirmed));
        assert_eq!(card.take(), trace[..=last]);
        assert_eq!(card.tree.borrow().contains(SOURCE), book_left);
        assert_eq!(card.tree.borrow().contains(&cache), cache_left);
        assert_eq!(result.is_some(), refresh);
        if let Some(result) = result {
            visit.apply(&card, result);
            assert_eq!(visit.state.list.selected, 0);
        } else {
            assert_eq!(visit.state.list.selected, 1);
        }
    }
}

#[derive(Default)]
struct Options {
    headline: Vec<u8>,
    actions: Vec<Action>,
    source: u32,
    submitted: usize,
    fallback: usize,
}
impl Popup<u32> for Options {
    fn active(&self) -> bool {
        !self.actions.is_empty()
    }
    fn show(&mut self, name: &[u8], actions: &[Action]) {
        self.headline = name.to_vec();
        self.actions = actions.to_vec();
    }
    fn current(&self, receipt: &u32) -> bool {
        self.source == *receipt
    }
    fn submit(
        &mut self,
        receipt: &u32,
        view: View<'_>,
        commands: &[Command],
        feedback: &Feedback,
    ) -> bool {
        assert_eq!(*receipt, self.source);
        assert!(!commands.is_empty());
        assert!(view.get(feedback.list.selected as usize).is_some());
        self.submitted += 1;
        true
    }
    fn plain(&mut self) {
        self.fallback += 1;
    }
}

#[test]
fn nested_delete_closes_children_before_mutation_and_removes_parents_last() {
    for reject in [false, true] {
        let card = Card::new(&[
            "/책/",
            "/책/sub/",
            "/책/sub/a.epub",
            "/책/sub/empty/",
            "/책/b.txt",
        ]);
        let mut visit = enter(&card, Launch::Books(b""));
        let mut popup = Options::default();
        visit.show_options(&mut popup).unwrap();
        assert_eq!(popup.headline, "책".as_bytes());
        assert_eq!(popup.actions, [Action::Open, Action::Delete]);
        assert!(visit.start_child(Action::Rename, |_| panic!()).is_none());
        visit
            .start_child(Action::Delete, |child| {
                let Child::Confirm { subject } = child else {
                    panic!()
                };
                assert_eq!(subject, "책/".as_bytes());
                true
            })
            .unwrap();
        card.take();
        if reject {
            card.fail("rmdir /책/sub");
        }
        let result = visit.dialog_returned(&card, Some(dialog::Result::Confirmed));
        assert_eq!(result.is_none(), reject);
        let mut calls = vec![
            "open /책/",
            "close /책/",
            "open /책/",
            "rewind /책/",
            "next 0",
            "close /책/b.txt",
            "lookup /책/b.txt",
            "remove /책/b.txt",
            "sleep /책/b.txt",
            "exists /책/b.txt.cache",
            "clip epub /책/b.txt",
            "next 1",
            "close /책/sub/",
            "next 2",
            "close /책/",
            "open /책/sub",
            "rewind /책/sub/",
            "next 0",
            "close /책/sub/a.epub",
            "lookup /책/sub/a.epub",
            "remove /책/sub/a.epub",
            "sleep /책/sub/a.epub",
            "exists /책/sub/a.epub.cache",
            "clip epub /책/sub/a.epub",
            "next 1",
            "close /책/sub/empty/",
            "next 2",
            "close /책/sub/",
            "open /책/sub/empty",
            "rewind /책/sub/empty/",
            "next 0",
            "close /책/sub/empty/",
            "rmdir /책/sub/empty",
            "rmdir /책/sub",
        ];
        if !reject {
            calls.push("rmdir /책/");
        }
        assert_eq!(card.take(), calls);
        assert_eq!(card.tree.borrow().len(), if reject { 3 } else { 1 });
    }
}

#[derive(Default)]
struct Fonts(Vec<(usize, usize)>);
impl Metrics for Fonts {
    fn wait_for_input(&self) -> bool {
        true
    }
    fn prewarm(&mut self, view: View<'_>, first: usize, count: usize) {
        assert!(count <= 24);
        let mut buf = [0; 512];
        for i in first..first + count {
            let len = view.label(i, false, &mut buf).unwrap();
            assert_eq!(buf[len], 0);
        }
        self.0.push((first, count));
    }
    fn extensions(&self) -> bool {
        true
    }
    fn icon_width(&self, _: &[u8]) -> i16 {
        0
    }
    fn width(&mut self, _: View<'_>, _: u32, _: i32, _: u8) -> Result<i32, Error> {
        Ok(28)
    }
    fn height(&mut self, _: View<'_>, _: u32, _: i32, _: u8, _: u8, _: i16) -> Result<i32, Error> {
        Ok(16)
    }
    fn line(&mut self, _: i32) -> Result<i32, Error> {
        Ok(16)
    }
}

fn layout() -> Layout {
    let mut layout = Layout::default();
    let rect = Rect {
        x: 0,
        y: 0,
        w: 400,
        h: 600,
    };
    layout.theme.screen = rect;
    layout.theme.safe = rect;
    layout.theme.row_min = 35;
    layout.theme.header_height = 40;
    layout.theme.touch = 1;
    layout
}

#[test]
fn popup_uses_only_current_rows_and_never_normalizes_lookup() {
    let (card, mut visit) = book();
    let mut fonts = Fonts::default();
    let mut popup = Options::default();
    visit
        .render(layout(), &mut fonts, |view, _, _| {
            let mut buf = [0; 512];
            let len = view.label(1, false, &mut buf).unwrap();
            assert_eq!(&buf[..len], "café".as_bytes());
            assert_eq!(view.extension(1, false), Some(b"".as_slice()));
            assert_eq!(view.extension(1, true), Some(b".epub".as_slice()));
            Some(7)
        })
        .unwrap();
    assert!(!visit.present_options(&mut popup));
    let rect = visit.hits.row(1).unwrap().rect;
    let update = visit.update(Input::default(), true, false, true, (rect.x, rect.y));
    assert_eq!(update.effect.kind, file::OPTIONS);
    assert!(matches!(
        visit.dispatch(&card, &mut popup, update.effect),
        Some(Route::Refresh)
    ));
    assert_eq!(popup.headline, "café.epub".as_bytes());
    assert_eq!(
        popup.actions,
        [Action::Open, Action::Delete, Action::Rename]
    );
    assert!(visit.show_options(&mut popup).is_none());
    assert!(visit.present_options(&mut popup));
    assert_eq!((popup.submitted, popup.fallback), (0, 1));
    popup.source = 7;
    assert!(visit.present_options(&mut popup));
    assert_eq!((popup.submitted, popup.fallback), (1, 1));
    let Route::Read(path) = visit.choose(&card, Action::Open).unwrap() else {
        panic!()
    };
    assert_eq!(path.bytes(), SOURCE.as_bytes());
    assert!(card.take().is_empty());
}

#[test]
fn replay_uses_only_visible_rows_then_reopens_once_on_refusal_or_completion() {
    for finish in [false, true] {
        let card = Card::new(&[]);
        for n in 0..60 {
            card.tree
                .borrow_mut()
                .insert(format!("/{n:02}-{}.txt", "x".repeat(40)));
        }
        let mut visit = enter(&card, Launch::Books(b""));
        let mut fonts = Fonts::default();
        let mut expected = Vec::new();
        for _ in 0..2 {
            visit
                .render(layout(), &mut fonts, |view, commands, _| {
                    assert_eq!(view.path, b"/");
                    expected = commands.to_vec();
                    Some(11)
                })
                .unwrap();
        }
        assert_eq!(fonts.0, [(0, 24)]);
        assert!(visit.commands.len() > 32);
        let mut nav = None;
        visit.exit(|r| *r == 11, |n| nav = Some(n));
        assert_eq!(visit.rows.len(), 0);
        drop(visit);
        card.take();
        let mut nav = nav.unwrap();
        assert!(
            nav.replay(&card, layout(), &mut fonts, |r, view, commands, _| {
                assert_eq!(*r, 11);
                assert!(view.get(0).is_some());
                assert!(view.get(59).is_none());
                assert_eq!(commands, expected);
                true
            })
        );
        assert!(card.take().is_empty());
        if finish {
            nav.finish_loading();
        }
        let mut attempts = 0;
        assert!(
            nav.replay(&card, layout(), &mut fonts, |_, view, commands, _| {
                attempts += 1;
                assert_eq!(commands, expected);
                view.get(59).is_some()
            })
        );
        assert_eq!(attempts, if finish { 1 } else { 2 });
        assert_eq!(card.take().iter().filter(|op| *op == "open /").count(), 1);
    }
}

#[test]
fn oversized_window_falls_back_to_one_scan_and_stale_receipt_is_not_handed_off() {
    let card = Card::new(&[]);
    for n in 0..20 {
        card.tree
            .borrow_mut()
            .insert(format!("/{n:02}{}.txt", "x".repeat(493)));
    }
    let mut fonts = Fonts::default();
    for current in [false, true] {
        let mut visit = enter(&card, Launch::Books(b"/"));
        assert_eq!(visit.rows.len(), 20);
        visit
            .render(layout(), &mut fonts, |_, _, _| Some(12))
            .unwrap();
        card.take();
        let mut nav = None;
        visit.exit(|_| current, |n| nav = Some(n));
        assert_eq!(nav.is_some(), current);
        if let Some(mut nav) = nav {
            assert!(nav.replay(&card, layout(), &mut fonts, |_, view, _, _| view
                .get(19)
                .is_some()));
            assert_eq!(card.take().iter().filter(|op| *op == "open /").count(), 1);
        }
    }
}

#[test]
fn real_children_return_owned_results_after_pop() {
    use crate::app::{dialog_tests, keyboard_tests};
    let _serial = dialog_tests::APP_LOCK.lock().unwrap();
    let app = keyboard_tests::files_parent();
    let (card, mut visit) = book();
    for shell in [false, true] {
        keyboard_tests::wifi_fail_keyboard(shell);
        assert!(visit.choose(&card, Action::Rename).is_none());
        assert!(visit.pending.is_none());
        assert!(card.take().is_empty());
    }
    for cancel in [true, false] {
        visit.choose(&card, Action::Rename).unwrap();
        let result = keyboard_tests::files_keyboard(app, cancel);
        let ActivityResult::Keyboard(Some(key)) = &result else {
            panic!()
        };
        assert_eq!(key.text(), (!cancel).then_some("café".as_bytes()));
        assert!(visit.returned(&card, result).is_none());
        assert!(card.take().is_empty());
    }
    dialog_tests::drop_app();
    let app = dialog_tests::files_parent();
    for cancel in [true, false] {
        visit.choose(&card, Action::Delete).unwrap();
        let result = dialog_tests::files_confirmation(app, cancel);
        assert_eq!(visit.returned(&card, result).is_none(), cancel);
        assert_eq!(card.take().is_empty(), cancel);
    }
    dialog_tests::drop_app();
}

#[test]
fn rejected_scene_suppresses_held_release_and_preserves_back() {
    let (card, mut visit) = book();
    let mut fonts = Fonts::default();
    visit
        .render(layout(), &mut fonts, |_, _, _| Some(10))
        .unwrap();
    assert!(visit.render(layout(), &mut fonts, |_, _, _| None).is_err());
    let held = Input {
        held: model::CONFIRM,
        ..Input::default()
    };
    assert_eq!(
        visit.update(held, false, true, false, (0, 0)).effect.kind,
        0
    );
    visit
        .render(layout(), &mut fonts, |_, _, _| Some(11))
        .unwrap();
    assert!(matches!(
        release(&mut visit, &card, model::CONFIRM),
        Route::Stay
    ));
    assert!(card.take().is_empty());
    assert!(visit.render(layout(), &mut fonts, |_, _, _| None).is_err());
    assert!(matches!(
        release(&mut visit, &card, model::BACK),
        Route::Refresh
    ));
    assert_eq!(visit.path(), b"/");
}

#[test]
fn failed_command_allocation_cannot_publish_a_stale_scene() {
    let (card, mut visit) = book();
    let mut fonts = Fonts::default();
    let probe = Probe::new(Allocation::array::<Command>(32).unwrap());
    probe.fail_next();
    assert_eq!(
        visit.render(layout(), &mut fonts, |_, _, _| panic!()),
        Err(Error::Capacity)
    );
    assert_eq!(probe.counts(), (1, 0, 0, 0, 1));
    assert!(visit.completed.is_none());
    assert!(card.take().is_empty());
}

#[test]
fn refused_chunk_or_index_publishes_no_partial_directory() {
    for chunk in [true, false] {
        let card = Card::new(&["/a.txt", "/b.txt"]);
        let probe = Rc::new(Probe::new(Allocation::new::<Scratch>()));
        if chunk {
            card.refuse_chunk.set(Some(probe.clone()));
        } else {
            card.refuse_index.set(Some(probe.clone()));
        }
        let visit = enter(&card, Launch::Books(b""));
        assert_eq!(visit.rows.len(), 0);
        let calls = card.take();
        assert_eq!(calls.iter().filter(|s| *s == "close /").count(), 2);
        assert_eq!(calls.iter().any(|s| s == "close /b.txt"), !chunk);
        drop(visit);
        assert_eq!(probe.counts(), (1, 1, 1, 0, 1));
    }
}
