use super::presentation::{Action, Chrome, Frame, Metrics, Stage, View};
use super::*;
use crate::app::{
    dialog_tests, home_test_allocator::Probe, keyboard_tests, Target, Transition, TransitionKind,
};
use core::{
    alloc::Layout as Allocation,
    cell::{Cell, RefCell},
};
use std::{collections::BTreeSet, rc::Rc};
use xp_ui::{
    home::file_view::{Feedback, Layout},
    scene::{Command, Error, Rect},
};

use crate::app::row_presenter::{Frozen, Key};
mod options;

// The host serializes visits. The firmware presenter must guard row access
// across tasks before enabling this shell on a board.
struct Owned<R, H> {
    visit: core::cell::RefCell<Box<Session<R>>>,
    host: H,
}

impl<R, H> Owned<R, H>
where
    Self: crate::app::Session + 'static,
{
    fn new(visit: Box<Session<R>>, host: H) -> Option<Owner> {
        let session: Box<dyn crate::app::Session> =
            crate::app::stable_owner::initialized(|| Self {
                visit: RefCell::new(visit),
                host,
            })?;
        Some(Owner::Session(session.into()))
    }
}

/// Synchronous loan. A popup may use only the exact source that supplied its rows.
pub trait Popup<R> {
    fn prewarm(&mut self);
    fn active(&self) -> bool;
    fn show(&mut self, headline: &[u8], options: &[Action]);
    fn current(&self, receipt: &R) -> bool;
    /// Stage the overlay synchronously. No panel writes until transfer.
    fn submit(&mut self, key: Key<R>, loan: Loan<'_>) -> bool;
    fn transfer(&mut self);
    fn plain(&mut self) -> bool;
}

impl<R: Copy + Eq> Session<R> {
    pub fn update(
        &mut self,
        input: Input,
        touch: bool,
        long_confirm: bool,
        long_touch: bool,
        gesture: (i16, i16),
    ) -> file::Update {
        let root = self.path() == b"/";
        Self::update_model(
            &mut self.model,
            &self.rows,
            root,
            input,
            touch,
            long_confirm,
            long_touch,
            gesture,
        )
    }

    pub fn dispatch(
        &mut self,
        io: &impl Storage,
        popup: &mut impl Popup<R>,
        effect: Effect,
    ) -> Option<Route> {
        match effect.kind {
            file::OPTIONS => {
                self.show_options(popup)?;
                Some(Route::Refresh)
            }
            DELETE => self.choose(io, presentation::Action::Delete),
            _ => self.navigate(io, effect),
        }
    }

    pub fn returned(&mut self, app: &App, io: &impl Storage, result: ActivityResult) {
        if let Some(reload) = complete(&mut self.pending, self.scratch.as_deref_mut(), io, result) {
            let guard = app.render_lock();
            self.apply(io, reload);
            drop(guard);
            app.request(false);
        }
    }

    fn dialog_returned(
        &mut self,
        io: &impl Storage,
        result: Option<dialog::Result>,
    ) -> Option<Reload> {
        delete(&mut self.pending, self.scratch.as_deref_mut(), io, result)
    }

    fn keyboard_returned(&mut self, io: &impl Storage, stem: Option<&[u8]>) -> Option<Reload> {
        rename(&mut self.pending, io, stem)
    }

    pub fn show_options(&mut self, popup: &mut impl Popup<R>) -> Option<()> {
        if popup.active() {
            return None;
        }
        self.show_using(|headline, actions| popup.show(headline, actions))
    }
    pub fn present_options(
        &self,
        popup: &mut impl Popup<R>,
        chrome: &dyn Chrome,
    ) -> Result<bool, Failure> {
        if !popup.active() {
            return Ok(false);
        }
        if let Some(frame) = &self.completed {
            if let Some(loan) = self.loan(|r| popup.current(r)) {
                popup.prewarm();
                if loan.label_signature(chrome) == Some(frame.labels)
                    && popup.current(&frame.key.source)
                    && popup.submit(frame.key, loan)
                    && popup.current(&frame.key.source)
                {
                    popup.transfer();
                    return Ok(true);
                }
            }
        }
        popup
            .plain()
            .then_some(true)
            .ok_or(Failure::Rejected(Error::Invalid))
    }

    pub fn freeze(&self, current: impl Fn(&R) -> bool, chrome: &dyn Chrome) -> Option<Frozen<R>> {
        let loan = self.loan(&current)?;
        let frame = self.completed.as_ref()?;
        Frozen::capture(frame.key, loan.commands, |emit| {
            let mut hash = 0;
            loan.labels(chrome, &mut |s| {
                hash = crate::app::row_presenter::extend(hash, s);
                emit(s)
            })?;
            (hash == frame.labels && current(&frame.key.source)).then_some(())
        })
    }

    pub fn render_frame(
        &mut self,
        layout: Layout,
        metrics: &mut impl Metrics,
        target: &mut impl ListTarget<R>,
        popup: &mut impl Popup<R>,
    ) -> Result<(), Failure> {
        if self.present_options(popup, metrics.chrome())? {
            return Ok(());
        }
        self.paint(layout, metrics, target)
    }

    pub fn paint(
        &mut self,
        layout: Layout,
        metrics: &mut impl Metrics,
        target: &mut impl ListTarget<R>,
    ) -> Result<(), Failure> {
        let (model, frame) = self.frame();
        frame.paint(model, layout, metrics, target, &mut Stage::default())
    }

    pub fn frame(&mut self) -> (&mut super::Model<State, hits::Layout, R>, Frame<'_, R>) {
        let frame = Frame::new(
            &self.directory,
            &self.rows,
            &mut self.commands,
            &mut self.prewarmed,
            &mut self.completed,
        );
        (&mut self.model, frame)
    }
}

#[derive(Default)]
pub(in crate::app) struct Card {
    tree: RefCell<BTreeSet<String>>,
    calls: RefCell<Vec<String>>,
    failure: RefCell<String>,
    pub(in crate::app) interrupt: Cell<Option<usize>>,
    hidden: Cell<bool>,
    pub(in crate::app) refuse_scratch: Cell<Option<Rc<Probe>>>,
    refuse_chunk: Cell<Option<Rc<Probe>>>,
    refuse_index: Cell<Option<Rc<Probe>>>,
}
fn text(bytes: &[u8]) -> &str {
    core::str::from_utf8(bytes).unwrap()
}
impl Card {
    pub(in crate::app) fn new(paths: &[&str]) -> Rc<Self> {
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
    pub(in crate::app) fn fail(&self, op: &str) {
        *self.failure.borrow_mut() = op.into();
    }
    pub(in crate::app) fn take(&self) -> Vec<String> {
        self.calls.take()
    }
    fn erase(&self, op: &str, path: &[u8]) -> bool {
        let name = text(path);
        self.record(format!("{op} {name}")) && self.tree.borrow_mut().remove(name)
    }
}
pub(in crate::app) struct Handle {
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
#[test]
fn card_names_stop_at_the_first_nul_and_default_to_root_only_for_folders() {
    let empty = Text::default();
    assert_eq!(empty.card_name(), c"");
    assert_eq!(empty.folder_name(), c"/");
    let name = Text::copy(b"/first\0second").unwrap();
    assert_eq!(name.folder_name(), c"/first");
    assert_eq!(name.bytes(), b"/first\0second");
    assert_eq!(Text::copy(b"/child").unwrap().card_name(), c"/child");
}

impl File for Handle {
    type Entry<'dir> = Handle;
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
}
impl storage::Entry for Handle {
    fn directory(&self) -> bool {
        File::directory(self)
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
    fn open(&self, path: &core::ffi::CStr) -> Option<Handle> {
        let path = path.to_bytes();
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
        if let Some(probe) = self.refuse_scratch.take() {
            probe.fail_next();
        }
        Some(Handle {
            card: self.clone(),
            path,
            children,
            at: 0,
            error: false,
        })
    }
    fn less(&self, a: &core::ffi::CStr, b: &core::ffi::CStr) -> bool {
        a.to_bytes() < b.to_bytes()
    }
    fn show_hidden(&self) -> bool {
        if let Some(probe) = self.refuse_chunk.take() {
            probe.fail_next();
        }
        self.hidden.get()
    }
    fn exists(&self, path: &core::ffi::CStr) -> bool {
        let path = path.to_bytes();
        self.record(format!("exists {}", text(path)));
        self.tree.borrow().contains(text(path))
    }
    fn remove(&self, path: &core::ffi::CStr) -> bool {
        let path = path.to_bytes();
        self.erase("remove", path)
    }
    fn remove_tree(&self, path: &core::ffi::CStr) -> bool {
        let path = path.to_bytes();
        self.erase("cache", path)
    }
    fn cache_path(&self, path: &[u8]) -> Option<Text> {
        self.record(format!("lookup {}", text(path)));
        Text::copy(format!("{}.cache", text(path)).as_bytes()).ok()
    }
    fn rmdir(&self, path: &core::ffi::CStr) -> bool {
        let path = path.to_bytes();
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
fn refused_placement_skips_the_factory() {
    let probe = Probe::new(Allocation::new::<Scratch>());
    let called = Cell::new(false);
    let build = || {
        called.set(true);
        [0u8; LIMIT]
    };
    probe.fail_next();
    let result = crate::app::stable_owner::initialized(build);
    assert!(result.is_none());
    assert_eq!(probe.counts(), (1, 0, 0, 0, 1));
    assert!(!called.get());
}

#[test]
fn allocation_boundaries() {
    let probe = Probe::new(Allocation::new::<Visit>());
    probe.fail_next();
    assert!(Visit::launch(Launch::Books(b""), Some).is_none());
    probe.fail_next();
    assert!(matches!(
        Visit::try_launch(Launch::PickFirmware, Some),
        Err(PickerAllocationFailed)
    ));
    let fixture = Fixture::new(false);
    for launch in [Launch::Books(b"/"), Launch::PickFirmware] {
        let owner = Visit::launch(launch, |visit| {
            probe.fail_next();
            fixture.owner(visit)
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
    assert_eq!(files.model.state.list.selected, 1);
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
    pick.model.state.list.selected = 1;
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
    pick.model.state.list.selected = 2;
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
                .dialog_returned(&card, Some(dialog::Result::Confirmed(u8::MAX)))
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
        card.tree.borrow_mut().insert("/책/1.epub".into());
        let target = format!("/책/{stem}.epub");
        let operation = format!("move {SOURCE} {target}");
        if collision {
            card.tree.borrow_mut().insert(target.clone());
        }
        if fail {
            card.fail(&operation);
        }
        child(&mut visit, Action::Rename, true);
        visit.model.state.list.selected = 0;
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
            assert_eq!(visit.model.state.list.selected, 0);
            continue;
        }
        assert!(card.tree.borrow().contains(&target));
        visit.apply(&card, reload.unwrap());
        assert_eq!(visit.model.state.list.selected, 2);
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
        card.tree.borrow_mut().remove("/책/0.epub");
        card.tree.borrow_mut().insert(cache.clone());
        if let Some(i) = failure {
            card.fail(&trace[i]);
        }
        child(&mut visit, Action::Delete, true);
        let result = visit.dialog_returned(&card, Some(dialog::Result::Confirmed(u8::MAX)));
        assert_eq!(card.take(), trace[..=last]);
        assert_eq!(card.tree.borrow().contains(SOURCE), book_left);
        assert_eq!(card.tree.borrow().contains(&cache), cache_left);
        assert_eq!(result.is_some(), refresh);
        if let Some(result) = result {
            visit.apply(&card, result);
            assert_eq!(visit.model.state.list.selected, 0);
            assert_eq!(visit.rows.len(), 0);
        } else {
            assert_eq!(visit.rows.len(), 2);
            assert_eq!(visit.model.state.list.selected, 1);
        }
    }
}

#[derive(Default)]
struct Options {
    headline: Vec<u8>,
    actions: Vec<Action>,
    source: u32,
    submitted: usize,
    warmed: bool,
    replace_during_submit: bool,
    overlay: Option<crate::app::row_presenter::Frozen<u32>>,
    fallback: usize,
}
impl Popup<u32> for Options {
    fn prewarm(&mut self) {
        self.warmed = true;
    }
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
    fn submit(&mut self, key: crate::app::row_presenter::Key<u32>, loan: Loan<'_>) -> bool {
        assert!(self.warmed);
        assert_eq!(key.source, self.source);
        assert!(!loan.commands.is_empty());
        assert!(loan
            .view
            .get(loan.feedback.list.selected as usize)
            .is_some());
        self.overlay = presenter::stage_popup(key, self);
        if self.replace_during_submit {
            self.source += 1
        }
        self.overlay.is_some()
    }
    fn transfer(&mut self) {
        assert!(self.overlay.is_some());
        self.submitted += 1;
    }
    fn plain(&mut self) -> bool {
        self.overlay = None;
        self.fallback += 1;
        true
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
        let result = visit.dialog_returned(&card, Some(dialog::Result::Confirmed(u8::MAX)));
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
        let mut paths = vec!["/"];
        if reject {
            paths.extend(["/책/", "/책/sub/"]);
        }
        assert_eq!(card.tree.borrow().iter().collect::<Vec<_>>(), paths);
    }
}

#[derive(Default)]
struct Fonts(Vec<(usize, usize)>);
impl Metrics for Fonts {
    fn prewarm(&mut self, view: View<'_>, first: usize, count: usize) {
        assert!(count <= 24);
        let mut buf = [0; 512];
        for i in first..first + count {
            let len = view.label(i, false, &mut buf).unwrap();
            assert_eq!(buf[len], 0);
        }
        self.0.push((first, count));
    }
    fn chrome(&self) -> &dyn presentation::Chrome {
        self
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
    assert!(!visit.present_options(&mut popup, &fonts).unwrap());
    let rect = visit.model.hits().unwrap().row(1).unwrap().rect;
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
    assert!(visit.present_options(&mut popup, &fonts).unwrap());
    assert_eq!((popup.submitted, popup.fallback), (0, 1));
    popup.source = 7;
    assert!(visit.present_options(&mut popup, &fonts).unwrap());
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
        assert!(nav.replay(
            &card,
            &mut layout(),
            &mut fonts,
            |_| true,
            |r, view, commands, _| {
                assert_eq!(*r, 11);
                assert!(view.get(0).is_some());
                assert!(view.get(59).is_none());
                assert_eq!(commands, expected);
                true
            }
        ));
        assert!(card.take().is_empty());
        if finish {
            nav.finish_loading();
        }
        let mut attempts = 0;
        assert!(nav.replay(
            &card,
            &mut layout(),
            &mut fonts,
            |_| true,
            |_, view, commands, _| {
                attempts += 1;
                assert_eq!(commands, expected);
                assert!(view.get(59).is_none());
                finish || attempts == 2
            }
        ));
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
            assert!(nav.replay(
                &card,
                &mut layout(),
                &mut fonts,
                |_| true,
                |_, view, _, _| view.get(0).is_some()
            ));
            assert_eq!(card.take().iter().filter(|op| *op == "open /").count(), 1);
        }
    }
}

// The host runs render and input serially. Its popup supplies an already
// resolved action, and the card and receipt stay local to this Files visit.
type Files = Owned<u32, Rc<Fixture>>;

struct Fixture {
    card: Rc<Card>,
    action: Cell<Option<Action>>,
    locked: fn() -> bool,
    destroyed: fn() -> usize,
    before: Cell<usize>,
    returned: Cell<usize>,
    notifications_at_return: Cell<usize>,
    replace_on_return: Cell<Option<Owner>>,
    progress_on_return: Cell<bool>,
    failed: Cell<usize>,
    exited: Cell<bool>,
    paint: Cell<bool>,
}

impl Fixture {
    fn new(dialog: bool) -> Rc<Self> {
        Rc::new(Self {
            card: Card::new(&["/책/", SOURCE, "/책/0.epub"]),
            action: Cell::new(None),
            locked: if dialog {
                dialog_tests::files_locked
            } else {
                keyboard_tests::wifi_locked
            },
            destroyed: if dialog {
                dialog_tests::files_destroyed
            } else {
                keyboard_tests::files_destroyed
            },
            before: Cell::default(),
            returned: Cell::default(),
            notifications_at_return: Cell::default(),
            replace_on_return: Cell::default(),
            progress_on_return: Cell::default(),
            failed: Cell::default(),
            exited: Cell::default(),
            paint: Cell::default(),
        })
    }

    fn owner(self: &Rc<Self>, visit: Box<Visit>) -> Option<Owner> {
        Files::new(visit, self.clone())
    }

    fn install(self: &Rc<Self>, app: &App) {
        let owner = Visit::launch(Launch::Books(SOURCE.as_bytes()), |v| self.owner(v)).unwrap();
        app.replace(owner);
        assert_eq!(app.target_facts().unwrap().kind, abi::FILES);
        assert!(!self.card.take().is_empty());
    }
}

impl crate::app::Session for Files {
    fn facts(&self) -> abi::LegacyFacts {
        abi::LegacyFacts {
            kind: abi::FILES,
            ..unsafe { core::mem::zeroed() }
        }
    }

    fn enter(&self, _: &App) {
        assert!(!(self.host.locked)());
        self.visit.borrow_mut().enter(&self.host.card);
    }

    fn input(&self, _: &App, input: Input) {
        let mut visit = self.visit.borrow_mut();
        assert!(visit.pending.is_none());
        if let Some(action) = self.host.action.take() {
            self.host.before.set((self.host.destroyed)());
            visit.choose(&self.host.card, action);
        } else {
            visit.update(input, false, false, false, (0, 0));
        }
    }

    fn render(&self, token: &mut abi::RenderToken) -> bool {
        assert!((self.host.locked)());
        assert_eq!(
            token.lock,
            core::ptr::NonNull::<u8>::dangling().as_ptr().cast()
        );
        self.visit
            .borrow_mut()
            .render(layout(), &mut Fonts::default(), |_, _, _| {
                self.host.paint.get().then_some(7)
            })
            .is_ok()
    }

    fn exit(&self) {
        assert!((self.host.locked)());
        assert!(!self.host.exited.replace(true));
        self.visit.borrow_mut().exit(|_| false, |_| unreachable!());
    }

    fn take_result(&self) -> ActivityResult {
        assert!((self.host.locked)());
        assert!(!self.host.exited.get());
        ActivityResult::Closed
    }

    fn returned(&self, app: &App, result: ActivityResult) {
        let f = &self.host;
        assert!(!(f.locked)());
        if !matches!(result, ActivityResult::Closed) {
            assert_eq!((f.destroyed)(), f.before.get() + 1);
        }
        let Some(Target::Session(target)) = app.signals.with(|s| s.target) else {
            panic!()
        };
        assert_eq!(
            target.as_ptr().cast::<Files>().cast_const(),
            self as *const Files
        );
        f.returned.set(f.returned.get() + 1);
        f.notifications_at_return
            .set(dialog_tests::files_notifications());
        let mut visit = self.visit.borrow_mut();
        visit.returned(app, &f.card, result);
        assert!(visit.pending.is_none());
        if f.progress_on_return.get() {
            // Like OPDS, show Loading before doing synchronous work.
            app.request(true);
            assert_eq!(
                dialog_tests::files_notifications(),
                f.notifications_at_return.get() + 1
            );
        }
        if let Some(next) = f.replace_on_return.take() {
            app.replace(next);
        }
    }

    fn failed_push(&self) {
        let f = &self.host;
        assert!(!(f.locked)());
        assert_eq!((f.destroyed)(), f.before.get() + 1);
        f.failed.set(f.failed.get() + 1);
        self.visit.borrow_mut().failed_push();
    }
}

#[test]
fn return_draw_waits_for_navigation() {
    let _serial = dialog_tests::APP_LOCK.lock().unwrap();
    let app = dialog_tests::build_app();
    let parent = Fixture::new(true);
    parent.install(app);
    for cancel in [true, false] {
        parent.action.set(Some(Action::Delete));
        app.activity_loop();
        dialog_tests::files_confirmation(app, cancel);
        assert_eq!(parent.card.tree.borrow().contains(SOURCE), cancel);
        // A confirmed delete also requests a draw. Count actual notifications
        // so a duplicate from the generic pop cannot hide behind the flag.
        assert_eq!(
            dialog_tests::files_notifications() - parent.notifications_at_return.get(),
            1,
            "cancel = {cancel}"
        );
    }
    let before = dialog_tests::files_notifications();
    app.request(false);
    assert_eq!(dialog_tests::files_notifications(), before);
    app.request(true);
    assert_eq!(dialog_tests::files_notifications(), before + 1);
    app.flush_update();
    assert_eq!(dialog_tests::files_notifications(), before + 2);
    dialog_tests::drop_app();
}

#[test]
fn return_progress_draw_is_immediate() {
    let _serial = dialog_tests::APP_LOCK.lock().unwrap();
    let app = dialog_tests::build_app();
    let parent = Fixture::new(true);
    parent.install(app);
    parent.progress_on_return.set(true);
    parent.action.set(Some(Action::Delete));
    app.activity_loop();
    dialog_tests::files_confirmation(app, true);
    assert_eq!(
        dialog_tests::files_notifications() - parent.notifications_at_return.get(),
        2
    );
    dialog_tests::drop_app();
}

#[test]
fn return_with_pending_replacement_skips_parent_draw() {
    let _serial = dialog_tests::APP_LOCK.lock().unwrap();
    let app = dialog_tests::build_app();
    let parent = Fixture::new(true);
    parent.install(app);
    let next = Fixture::new(true);
    let owner = Visit::launch(Launch::PickFirmware, |v| next.owner(v)).unwrap();
    parent.replace_on_return.set(Some(owner));
    parent.action.set(Some(Action::Delete));
    app.activity_loop();
    dialog_tests::files_confirmation(app, true);
    assert!(parent.exited.get());
    assert_eq!(app.navigation.pending_kind(), TransitionKind::None);
    assert_eq!(
        dialog_tests::files_notifications(),
        parent.notifications_at_return.get()
    );
    dialog_tests::drop_app();
}

#[test]
fn real_children_return_owned_results_after_pop() {
    let _serial = dialog_tests::APP_LOCK.lock().unwrap();
    for dialog in [false, true] {
        let app = if dialog {
            dialog_tests::build_app()
        } else {
            keyboard_tests::build_app()
        };
        let f = Fixture::new(dialog);
        let probe = Probe::new(Allocation::new::<Visit>());
        f.install(app);
        let action = if dialog {
            Action::Delete
        } else {
            Action::Rename
        };
        for shell in [false, true] {
            if dialog {
                dialog_tests::files_fail_dialog(shell);
            } else {
                keyboard_tests::wifi_fail_keyboard(shell);
            }
            f.action.set(Some(action));
            app.activity_loop();
            assert_eq!(app.navigation.pending_kind(), TransitionKind::None);
            assert_eq!(app.navigation.parent_count(), 0);
            assert_eq!((f.destroyed)(), usize::from(shell));
            if dialog {
                assert_eq!(dialog_tests::files_notifications(), usize::from(shell));
            }
            assert!(f.card.take().is_empty());
        }
        for cancel in [true, false] {
            f.action.set(Some(action));
            app.activity_loop();
            assert_eq!(app.navigation.parent_count(), 1);
            if dialog {
                assert!(matches!(app.navigation.current(), Some(Target::Dialog(_))));
                dialog_tests::files_confirmation(app, cancel);
            } else {
                assert!(matches!(
                    app.navigation.current(),
                    Some(Target::Keyboard(_))
                ));
                keyboard_tests::files_keyboard(app, cancel);
            }
            assert_eq!(f.returned.get(), if cancel { 1 } else { 2 });
            assert_eq!(app.navigation.parent_count(), 0);
            assert_eq!(app.target_facts().unwrap().kind, abi::FILES);
            assert_eq!(f.card.take().is_empty(), cancel);
        }
        assert!(!f.card.tree.borrow().contains(SOURCE));
        assert_eq!(f.card.tree.borrow().contains("/책/caf.epub"), !dialog);
        assert!(!f.exited.get());
        let next = Fixture::new(dialog);
        app.replace(Visit::launch(Launch::PickFirmware, |v| next.owner(v)).unwrap());
        assert!(app.navigation.drain(app));
        assert!(f.exited.get());
        assert_eq!(Rc::strong_count(&f), 1);
        dialog_tests::drop_app();
        assert_eq!(probe.counts(), (2, 2, 2, 0, 0));
    }
}

#[test]
fn session_pop_extracts_before_exit_and_restores_parent() {
    let _serial = dialog_tests::APP_LOCK.lock().unwrap();
    let app = dialog_tests::build_app();
    let parent = Fixture::new(true);
    parent.install(app);
    let child = Fixture::new(true);
    let owner = Visit::launch(Launch::PickFirmware, |v| child.owner(v)).unwrap();
    app.navigation.queue(Transition::Push(owner));
    assert!(app.navigation.drain(app));
    app.navigation.queue(Transition::Pop);
    assert!(app.navigation.drain(app));
    assert_eq!(Rc::strong_count(&child), 1);
    assert!(child.exited.get());
    assert_eq!(parent.returned.get(), 1);
    assert!(!parent.exited.get());
    dialog_tests::drop_app();
}

#[test]
fn failed_stack_growth_clears_action_after_drop_and_preserves_render_target() {
    let _serial = dialog_tests::APP_LOCK.lock().unwrap();
    let app = dialog_tests::build_app();
    let f = Fixture::new(true);
    f.install(app);
    let Some(Target::Session(target)) = app.navigation.current() else {
        panic!()
    };
    f.action.set(Some(Action::Delete));
    unsafe { target.as_ref() }.input(app, Input::default());
    assert_eq!(app.navigation.pending_kind(), TransitionKind::Push);
    let probe = Probe::new(Allocation::new::<Visit>());
    probe.fail_next();
    assert!(app.navigation.drain(app));
    assert_eq!(probe.counts().4, 1);
    assert_eq!(f.failed.get(), 1);
    assert_eq!(f.returned.get(), 0);
    assert_eq!(app.navigation.parent_count(), 0);
    assert!(f.card.take().is_empty());
    f.action.set(Some(Action::Delete));
    app.activity_loop();
    dialog_tests::files_confirmation(app, true);
    assert_eq!(f.returned.get(), 1);
    let guard = app.render_lock();
    for accepted in [false, true] {
        f.paint.set(accepted);
        let mut token = abi::RenderToken { lock: guard.token };
        unsafe { crate::app::xp_app_render(&mut token) };
        assert_eq!(token.lock, guard.token);
        assert_eq!(app.signals.with(|s| s.visit == s.painted_visit), accepted);
    }
    drop(guard);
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

use super::presentation::{Loan, Target as ListTarget};
use crate::app::row_presenter::{Cuts, Failure, Surface};
struct Screen<F> {
    encoded: bool,
    live: Option<u32>,
    paint: Option<F>,
    resident: bool,
    transfers: usize,
    queued: usize,
}
impl<F> Screen<F> {
    fn new(paint: F) -> Self {
        Self {
            live: None,
            encoded: false,
            paint: Some(paint),
            resident: true,
            transfers: 0,
            queued: 0,
        }
    }
}
impl<F> Surface<u32> for Screen<F> {
    fn source(&self) -> Option<u32> {
        self.live
    }
    fn forget(&mut self, s: u32) {
        assert_eq!(self.live.take(), Some(s))
    }
    fn uses_bands(&self) -> bool {
        true
    }
    fn wait_for_input(&self) -> bool {
        self.resident
    }
    fn requeue(&mut self) {
        self.queued += 1
    }
    fn transfer(&mut self) {
        self.transfers += 1
    }
}
impl<F: FnOnce(View<'_>, &[Command], &Feedback) -> Option<u32>> ListTarget<u32> for Screen<F> {
    fn encode_before_loan(&self) -> bool {
        self.encoded
    }
    fn band(&mut self, l: Loan<'_>, _: &mut Cuts) -> Option<u32> {
        self.live = self.paint.take().unwrap()(l.view, l.commands, l.feedback);
        self.live
    }
    fn buffered(&mut self, _: Loan<'_>) -> Option<u32> {
        panic!("resident")
    }
}
impl Visit {
    fn render(
        &mut self,
        layout: Layout,
        fonts: &mut impl Metrics,
        present: impl FnOnce(View<'_>, &[Command], &Feedback) -> Option<u32>,
    ) -> Result<(), Error> {
        let mut screen = Screen::new(present);
        self.render_frame(layout, fonts, &mut screen, &mut Options::default())
            .map_err(|failure| match failure {
                Failure::Rejected(e) => e,
                _ => panic!("{failure:?}"),
            })?;
        assert_eq!(screen.transfers, 1);
        Ok(())
    }
}
mod presenter;

#[test]
fn clipping_refusal_stops_the_walk_before_next_child_or_rmdir() {
    let card = Card::new(&["/s/", "/s/a.txt", "/s/b.txt"]);
    card.fail("clip epub /s/a.txt");
    assert!(storage::delete(&card, Text::copy(b"/s").unwrap(), &mut [0; LIMIT]).is_none());
    assert_eq!(
        card.take(),
        [
            "open /s",
            "close /s/",
            "open /s",
            "rewind /s/",
            "next 0",
            "close /s/a.txt",
            "lookup /s/a.txt",
            "remove /s/a.txt",
            "sleep /s/a.txt",
            "exists /s/a.txt.cache",
            "clip epub /s/a.txt",
            "close /s/",
        ]
    );
    assert_eq!(
        *card.tree.borrow(),
        BTreeSet::from(["/".into(), "/s/".into(), "/s/b.txt".into()])
    );
}

#[test]
fn stale_prepared_source_is_withdrawn_before_one_retry() {
    use crate::app::row_presenter::{present, Prepared};

    struct Trace(Vec<String>);
    impl Surface<u32> for Trace {
        fn source(&self) -> Option<u32> {
            Some(7)
        }
        fn uses_bands(&self) -> bool {
            true
        }
        fn wait_for_input(&self) -> bool {
            false
        }
        fn transfer(&mut self) {
            panic!("stale")
        }
        fn forget(&mut self, source: u32) {
            assert_eq!(source, 7);
            self.0.push("withdraw".into());
        }
        fn requeue(&mut self) {
            self.0.push("retry".into());
        }
    }
    let mut model = Model::<_, u32, u32>::new(State::new(0, false));
    let mut trace = Trace(Vec::new());
    let result = present(
        &mut model,
        &mut trace,
        |_, target| {
            target.0.push("prepare".into());
            Ok(Prepared {
                source: 7,
                hits: &3,
                feedback: (),
            })
        },
        |_, gate, _, _| gate.publish(false),
        |_, _, _| panic!("no layout failure"),
    );
    assert_eq!(result, Err(Failure::Stale));
    assert_eq!(trace.0, ["prepare", "withdraw", "retry"]);
    assert!(model.hits().is_none());
}

#[test]
fn composed_entry_keeps_the_original_bytes_for_rename() {
    let raw = "e\u{301}te\u{301}.txt";
    let path = format!("/{raw}");
    let card = Card::new(&[&path]);
    let mut visit = enter(&card, Launch::Books(b"/"));
    card.take();
    visit
        .start_child(Action::Rename, |child| {
            let Child::Keyboard { initial, .. } = child else {
                panic!()
            };
            assert_eq!(initial, "été".as_bytes());
            true
        })
        .unwrap();
    let reload = visit.keyboard_returned(&card, Some(b"summer")).unwrap();
    assert_eq!(
        card.take(),
        [
            "exists /summer.txt".to_owned(),
            format!("move {path} /summer.txt"),
            "sleep /summer.txt".to_owned()
        ]
    );
    visit.apply(&card, reload);
    assert_eq!(visit.selected(), Some(&b"summer.txt"[..]));
}

#[test]
fn popup_activation() {
    let empty = Card::new(&[]);
    let mut visit = enter(&empty, Launch::Books(b""));
    assert!(visit.show_using(|_, _| panic!()).is_none());
    let picker = enter(&empty, Launch::PickFirmware);
    assert_eq!(picker.activate().kind, 0);
    empty.tree.borrow_mut().insert("/a.bin".into());
    let mut picker = enter(&empty, Launch::PickFirmware);
    assert_eq!(picker.activate().kind, file::PICK);
    picker.model.state.list.selected = -1;
    assert_eq!(picker.activate().kind, 0);

    let card = Card::new(&["/A/", "/B/", "/second.epub"]);
    for (index, title, kind, count) in [
        (1, "B", file::DIRECTORY, 2),
        (2, "second.epub", file::OPEN, 3),
    ] {
        for (touch, reveal, hold_row) in [
            (false, false, false),
            (true, false, false),
            (true, true, false),
            (true, false, true),
        ] {
            let mut v = enter(&card, Launch::Books(b""));
            v.render(layout(), &mut Fonts::default(), |_, _, _| Some(7))
                .unwrap();
            let rect = v.model.hits().unwrap().row(index as usize).unwrap().rect;
            v.model.state.list.selected = if hold_row { 0 } else { index };
            v.model.state.list.top = 1;
            if reveal {
                v.model.state.revealed = index;
            }
            let update = v.update(
                Input::default(),
                touch,
                !hold_row,
                hold_row,
                (rect.x, rect.y),
            );
            assert_eq!(update.effect.kind, file::OPTIONS);
            let mut popup = Options::default();
            assert!(matches!(
                v.dispatch(&card, &mut popup, update.effect),
                Some(Route::Refresh)
            ));
            assert_eq!(popup.headline, title.as_bytes());
            assert_eq!(popup.actions.len(), count);
            let effect = v.activate();
            assert_eq!((effect.kind, effect.value), (kind, index));
            assert_eq!(
                (v.model.state.list.selected, v.model.state.list.top),
                (index, 1)
            );
            let route = v.choose(&card, Action::Open).unwrap();
            if kind == file::DIRECTORY {
                assert!(matches!(route, Route::Refresh));
                assert_eq!(v.path(), b"/B");
            } else {
                assert!(matches!(route, Route::Read(path) if path.bytes()==b"/second.epub"));
            }
        }
    }
}

#[test]
fn rejected_input_matrix() {
    let card = Card::new(&["/A/", "/A/a.epub", "/A/a.bin"]);
    for first in [false, true] {
        for build in [false, true] {
            for picker in [false, true] {
                for root in [false, true] {
                    for held_ms in [0, 1001] {
                        let mut v = enter(
                            &card,
                            if picker {
                                Launch::PickFirmware
                            } else {
                                Launch::Books(b"")
                            },
                        );
                        let confirm = Input {
                            released: model::CONFIRM,
                            ..Input::default()
                        };
                        assert_eq!(
                            v.update(confirm, false, false, false, (0, 0)).effect.kind,
                            file::DIRECTORY
                        );
                        if !root {
                            release(&mut v, &card, model::CONFIRM);
                        }
                        let mut fonts = Fonts::default();
                        if first {
                            v.render(layout(), &mut fonts, |_, _, _| Some(1)).unwrap();
                        }
                        let mut bad = layout();
                        if build {
                            bad.theme.screen.w = 0;
                        }
                        assert!(v
                            .render(bad, &mut fonts, |_, _, _| {
                                assert!(!build);
                                None
                            })
                            .is_err());
                        card.take();
                        for button in [model::CONFIRM, model::NAV_NEXT, model::POWER] {
                            for i in [
                                Input {
                                    pressed: button,
                                    held: button,
                                    held_ms: 1001,
                                    ..Input::default()
                                },
                                Input {
                                    released: button,
                                    ..Input::default()
                                },
                            ] {
                                assert_eq!(v.update(i, false, false, false, (0, 0)).effect.kind, 0);
                            }
                        }
                        for touch_flags in [
                            model::TOUCH_PRESSED | model::TOUCH_HELD,
                            model::TOUCH_RELEASED,
                        ] {
                            let i = Input {
                                touch_flags,
                                ..Input::default()
                            };
                            assert_eq!(v.update(i, true, false, false, (0, 0)).effect.kind, 0);
                        }
                        assert_eq!(v.model.state.list.selected, 0);
                        let back = Input {
                            released: model::BACK,
                            held_ms,
                            ..Input::default()
                        };
                        let expected = v.model.state.update_bound(back, v.facts()).effect;
                        let got = v.update(back, false, false, false, (0, 0)).effect;
                        assert_eq!((got.kind, got.value), (expected.kind, expected.value));
                        assert!(card.take().is_empty());
                        v.render(layout(), &mut fonts, |_, _, _| Some(2)).unwrap();
                        assert_ne!(
                            v.update(confirm, false, false, false, (0, 0)).effect.kind,
                            0
                        );
                    }
                }
            }
        }
    }
}
