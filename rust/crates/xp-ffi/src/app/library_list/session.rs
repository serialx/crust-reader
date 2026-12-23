//! One Library visit. App's render token serializes file, row and widget
//! replacement. Input borrows only the published model under the signal lock.
use super::*;
use crate::app::{
    self as application, dialog,
    files::device::{self, XP_FILES_PHYSICAL},
    keyboard,
    resources::Text,
    row_presenter::{self, Lock, Model},
    ActivityResult, App, Owner, Services,
};
use core::{
    cell::{Cell, UnsafeCell},
    mem::{self, MaybeUninit},
    ptr::NonNull,
};
use xp_core::i18n::ids::*;
use xp_ui::{
    home::{
        hits,
        library::{self, Facts, State},
        library_view::Layout,
    },
    model::{self, Input},
};
mod paint;
mod rows;
use paint::Frame;
#[cfg(all(feature = "display-uc8253", target_os = "none"))]
pub(in crate::app) use paint::{replay_label, HeaderHits, Navigation, Window};
use rows::{Book, Shelf};

#[repr(C)]
struct Physical {
    init: unsafe extern "C" fn(*mut c_void),
    close: unsafe extern "C" fn(*mut c_void, u8),
    destroy: unsafe extern "C" fn(*mut c_void),
    metadata: unsafe extern "C" fn() -> bool,
    enter: unsafe extern "C" fn(i16) -> bool,
    held: unsafe extern "C" fn() -> u8,
    show: unsafe extern "C" fn(*mut c_void, *const u8, *const u8, *const *const u8, i32, *mut i32),
    layout: unsafe extern "C" fn(*mut Layout),
    position: unsafe extern "C" fn(*mut u8, *const u8, i32, i32),
    icon: unsafe extern "C" fn(*const u8, *mut i16) -> u8,
    page: unsafe extern "C" fn(u16, *const u8),
    summary: unsafe extern "C" fn(*const Stats, bool),
    #[cfg(not(feature = "band-only"))]
    draw: unsafe extern "C" fn(
        *const xp_ui::scene::Command,
        xp_ui::scene::Rect,
        *const u8,
        *mut paint::HeaderHits,
    ),
}
extern "C" {
    static XP_LIBRARY_PHYSICAL: Physical;
}
fn physical() -> &'static Physical {
    unsafe { &XP_LIBRARY_PHYSICAL }
}
fn current() -> &'static App {
    app().unwrap_or_else(|| unsafe { crate::abort() })
}
fn label(id: u16) -> abi::Text {
    unsafe { current().resources.translate_terminated(id).text() }
}
fn log(message: &[u8]) {
    let leaves = current().epub;
    unsafe {
        if (leaves.log_enabled)(0) != 0 {
            (leaves.log)(
                0,
                abi::Text::from_bytes(b"ACT"),
                abi::Text::from_bytes(message),
            )
        }
    }
}

type Publication = Model<State, hits::Layout, u32>;
struct Locked<'a>(&'a UnsafeCell<Publication>);
impl Lock<State, hits::Layout, u32> for Locked<'_> {
    fn with<T>(&mut self, f: impl FnOnce(&mut Publication) -> T) -> T {
        current().signals.with(|_| unsafe { f(&mut *self.0.get()) })
    }
}
#[derive(Clone, Copy, PartialEq)]
enum Retry {
    Idle,
    #[cfg(all(feature = "display-uc8253", target_os = "none"))]
    Press,
    Release,
}
enum Pending {
    Options(Book, bool),
    Remove(Text, bool),
    Delete(Text),
    Search,
}
struct Screen {
    model: UnsafeCell<Publication>,
    shelf: UnsafeCell<Shelf>,
    frame: UnsafeCell<Frame>,
    snapshot: UnsafeCell<State>,
    file: UnsafeCell<MaybeUninit<[usize; 4]>>,
    widget: UnsafeCell<MaybeUninit<[usize; 180]>>,
    chosen: Cell<i32>,
    pending: Cell<Option<Pending>>,
    // Loop-only snapshot. Painting can hold an exclusive borrow of Shelf.
    input_facts: Cell<(Facts, u8)>,
    retry: Cell<Retry>,
}
// Keep initial model and hit-map construction off unrelated App::create paths.
#[inline(never)]
pub(in crate::app) fn create() -> Option<Owner> {
    unsafe {
        Owner::session(|out: *mut Screen| {
            (&raw mut (*out).model).write(UnsafeCell::new(Model::new(State::default())));
            (&raw mut (*out).shelf).write(UnsafeCell::new(Shelf::default()));
            (&raw mut (*out).snapshot).write(Default::default());
            Frame::init((&raw mut (*out).frame).cast());
            (physical().init)((&raw mut (*out).file).cast());
            (XP_FILES_PHYSICAL.init)((&raw mut (*out).widget).cast());
            (&raw mut (*out).chosen).write(Cell::new(-1));
            (&raw mut (*out).pending).write(Cell::new(None));
            (&raw mut (*out).input_facts).write(Cell::new(Default::default()));
            (&raw mut (*out).retry).write(Cell::new(Retry::Idle));
        })
    }
}
impl Drop for Screen {
    fn drop(&mut self) {
        unsafe {
            (XP_FILES_PHYSICAL.destroy)(self.widget.get().cast());
            (physical().destroy)(self.file.get().cast())
        }
    }
}
impl Screen {
    fn lock(&self) -> Locked<'_> {
        Locked(&self.model)
    }
    fn commit(&self, s: &Shelf, state: State) {
        self.input_facts.set((s.facts(&state), s.pins));
        self.lock().with(|m| {
            m.changed();
            m.state = state;
        });
    }
    fn suppress(&self, entry: bool) {
        let held = unsafe { (physical().held)() };
        self.lock().with(|m| {
            m.state.suppress_confirm = held & 1;
            m.state.suppress_back = if entry { 0 } else { (held >> 1) & 1 };
        });
    }
    #[inline(never)]
    fn open(&self, s: &mut Shelf, entry: bool) -> bool {
        s.close();
        let mut reason = 0;
        let file = self.file.get().cast();
        unsafe {
            if xp_library_list_open(
                &mut s.index,
                file,
                entry,
                entry && (physical().metadata)(),
                &mut reason,
            ) {
                return true;
            }
            (physical().close)(file, reason);
        }
        false
    }
    #[inline(never)]
    fn rebuild(&self, s: &mut Shelf) -> bool {
        let a = current();
        let title = label(STR_LIBRARY_REBUILDING);
        #[cfg(all(feature = "display-uc8253", target_os = "none"))]
        let bands = unsafe {
            application::popup::xp_native_popup_band(
                title.data,
                &mut Default::default(),
                -1,
                #[cfg(not(feature = "band-only"))]
                false,
                ptr::null(),
            )
        };
        #[cfg(not(all(feature = "display-uc8253", target_os = "none")))]
        let bands = false;
        if !bands {
            unsafe {
                a.resources.popup_draw(title);
            }
        }
        s.close();
        let mut stats = Stats::default();
        let build =
            |stats: &mut Stats| xp_library_rebuild(stats, unsafe { (physical().metadata)() });
        let ok = build(&mut stats);
        #[cfg(all(feature = "display-uc8253", target_os = "none"))]
        let mut ok = ok;
        #[cfg(all(feature = "display-uc8253", target_os = "none"))]
        if !ok && bands && stats.out_of_memory {
            unsafe { a.epub.font_release(a.resources.font_owner) };
            ok = build(&mut stats);
            if !ok && stats.out_of_memory {
                self.open(s, false);
                unsafe {
                    application::popup::xp_native_popup_band(
                        ptr::null(),
                        &mut Default::default(),
                        -1,
                        #[cfg(not(feature = "band-only"))]
                        false,
                        ptr::null(),
                    );
                }
                self.retry.set(Retry::Press);
                return false;
            }
        }
        unsafe { (physical().summary)(&stats, ok) }
        self.open(s, false);
        true
    }
    fn finish(&self, s: &mut Shelf) {
        let mut state = self.lock().with(|m| m.state);
        state.degraded = u8::from(!s.index.file.is_null() && s.index.header.flags & 1 != 0);
        s.resolve(&state);
        self.commit(s, state);
        self.suppress(true);
        // Share the pending entry paint, or schedule one after a later rebuild retry.
        current().request(false)
    }
    fn reset(&self, s: &mut Shelf) {
        let mut state = self.lock().with(|m| m.state);
        s.filter(&mut state);
        s.resolve(&state);
        state.rebuilt(s.facts(&state).count);
        self.commit(s, state);
    }
    fn read(&self, s: &mut Shelf, path: Text) {
        s.close();
        current().navigate(abi::Launch::new(
            abi::READER,
            abi::LaunchPayload::Reader(abi::ReaderLaunch {
                path: path.wire(),
                fast_initial: 0,
            }),
        ));
    }
    #[inline(never)]
    fn confirm(&self, s: &mut Shelf, book: Book, delete: bool) {
        let reopen = delete || !s.index.file.is_null();
        s.close();
        let descriptor = dialog::Launch {
            heading: label(if delete {
                STR_DELETE_ITEM_CONFIRM
            } else {
                STR_REMOVE_FROM_RECENTS
            }),
            body: book.title.wire(),
            style: delete as u8,
            ..unsafe { mem::zeroed() }
        };
        match unsafe { dialog::xp_app_dialog_push(&descriptor) } {
            dialog::Push::Pending => {
                self.pending.set(Some(if delete {
                    Pending::Delete(book.path)
                } else {
                    Pending::Remove(book.path, reopen)
                }));
                return;
            }
            dialog::Push::Rejected => current().request(false),
            dialog::Push::Unavailable => {}
        }
        if reopen {
            self.open(s, false);
        }
    }
    fn options(&self, book: Book, pinned: bool) {
        let mut items = [
            STR_OPEN,
            STR_REMOVE_FROM_RECENTS,
            STR_DELETE,
            STR_LIBRARY_REBUILD,
        ]
        .map(|id| label(id).data);
        if !pinned {
            items[1] = items[0];
        }
        let items = &items[(!pinned) as usize..];
        self.chosen.set(-1);
        unsafe {
            (physical().show)(
                self.widget.get().cast(),
                label(STR_LIBRARY).data,
                book.title.wire().data,
                items.as_ptr(),
                items.len() as i32,
                self.chosen.as_ptr(),
            )
        }
        self.pending.set(Some(Pending::Options(book, pinned)));
        current().request(false);
    }
    #[inline(never)]
    fn choose(&self, choice: i32) {
        let Some(Pending::Options(book, pinned)) = self.pending.take() else {
            return;
        };
        self.suppress(false);
        let _guard = current().render_lock();
        let s = unsafe { &mut *self.shelf.get() };
        match (choice, pinned) {
            (0, _) => self.read(s, book.path),
            (1, true) => self.confirm(s, book, false),
            (1, false) | (2, true) => self.confirm(s, book, true),
            (2, false) | (3, true) => {
                if self.rebuild(s) {
                    self.reset(s);
                    current().request(true)
                }
            }
            _ => {}
        }
    }
    #[inline(never)]
    fn apply(&self, e: model::Effect) {
        use library::*;
        const ACTIVATE: u8 = model::EffectKind::Activate as u8;
        if e.invalidate != 0 {
            current().request(false);
        }
        if e.kind == HOME {
            current().go_home(0, false);
            return;
        }
        if !matches!(
            e.kind,
            ACTIVATE
                | OPEN_PINNED
                | OPTIONS
                | DELETE
                | SEARCH
                | COLLAPSE
                | EXPAND_SELECTED
                | EXPAND
                | CLEAR_QUERY
                | SORT
                | REBUILD
        ) {
            return;
        }
        let _guard = current().render_lock();
        let s = unsafe { &mut *self.shelf.get() };
        let mut state = self.lock().with(|m| m.state);
        if matches!(e.kind, SORT | COLLAPSE | EXPAND_SELECTED)
            && self.lock().with(|m| m.gate.failed())
        {
            current().request(false);
            return;
        }
        match e.kind {
            ACTIVATE | OPEN_PINNED | OPTIONS | DELETE => {
                let Some(book) = s.book(&state, e.value, matches!(e.kind, OPTIONS | DELETE)) else {
                    return;
                };
                match e.kind {
                    OPTIONS => self.options(book, e.value < i32::from(state.pinned(s.pins))),
                    DELETE => self.confirm(s, book, true),
                    _ => self.read(s, book.path),
                }
                return;
            }
            SEARCH => {
                if keyboard::launch(&keyboard::Launch {
                    title: label(STR_LIBRARY_SEARCH),
                    initial: s.query.wire(),
                    maximum: 48,
                    input_type: 0,
                }) {
                    self.pending.set(Some(Pending::Search));
                }
                return;
            }
            COLLAPSE => {
                if !state.groupable(s.facts(&state).books)
                    || !s.groups(&state, false)
                    || !state.event(8, e.value, 0, &s.groups)
                {
                    return;
                }
            }
            EXPAND_SELECTED => {
                if !state.event(9, e.value, 0, &s.groups) {
                    return;
                }
            }
            EXPAND => state.expand(-1),
            CLEAR_QUERY => {
                s.query.clear();
                s.filter(&mut state);
                state.event(10, 0, 0, &[]);
            }
            SORT => {
                state.sort_begin(e.value);
                s.filter(&mut state);
                state.sort_finish(e.value as u8);
                s.overlap(&state);
            }
            REBUILD => {
                if self.rebuild(s) {
                    self.reset(s);
                    current().request(true)
                }
                return;
            }
            _ => return,
        }
        self.commit(s, state);
        current().request(false)
    }
}
impl application::Session for Screen {
    fn facts(&self) -> abi::LegacyFacts {
        abi::LegacyFacts {
            kind: abi::LIBRARY,
            ..unsafe { mem::zeroed() }
        }
    }
    fn enter(&self, a: &App) {
        let _guard = a.render_lock();
        log(b"Entering activity: Library");
        let opened = unsafe {
            (physical().enter)(a.resources.line_height(paint::theme().theme.body_font) as i16)
        };
        self.lock().with(|m| m.state.opened_only = opened.into());
        a.request(false);
        let s = unsafe { &mut *self.shelf.get() };
        if self.open(s, true) || self.rebuild(s) {
            self.finish(s)
        }
    }
    fn input(&self, a: &App, mut input: Input) {
        if self.retry.get() != Retry::Idle {
            if input.pressed != 0 || input.touch_flags & model::TOUCH_PRESSED != 0 {
                // The painter tests the retry state under the render token.
                let _guard = a.render_lock();
                self.retry.set(Retry::Release)
            }
            if self.retry.get() == Retry::Release
                && (input.released != 0 || input.touch_flags & model::TOUCH_RELEASED != 0)
            {
                let _guard = a.render_lock();
                self.retry.set(Retry::Idle);
                let s = unsafe { &mut *self.shelf.get() };
                if self.rebuild(s) {
                    if self.lock().with(|m| m.hits().is_some()) {
                        self.reset(s)
                    }
                    self.finish(s)
                }
            }
            return;
        }
        let popup = unsafe {
            a.epub
                .popup_input(NonNull::new_unchecked(self.widget.get().cast()))
        };
        if popup.consumed != 0 {
            let selected = self.chosen.replace(-1);
            if selected >= 0 {
                self.choose(selected)
            } else if unsafe { (a.epub.popup_active)(self.widget.get().cast()) } == 0 {
                self.pending.take();
            }
            if popup.changed != 0 {
                a.request(false)
            }
            return;
        }
        let mut lock = self.lock();
        let (ready, failed) = lock.with(|m| (m.hits().is_some(), m.gate.failed()));
        let gesture =
            unsafe { (XP_FILES_PHYSICAL.gesture)(!failed, ready, application::home_action()) };
        let (mut f, pins) = self.input_facts.get();
        f.touch = gesture.touch.into();
        let update = lock.with(|m| {
            if m.gate.needs_input() {
                let admission = m.gate.input(&input);
                if admission.consume {
                    let mut u = if m.gate.failed() && input.released & model::BACK != 0 {
                        m.state.update_bound(
                            Input {
                                released: model::BACK,
                                held_ms: input.held_ms,
                                ..Default::default()
                            },
                            f,
                            pins,
                        )
                    } else {
                        Default::default()
                    };
                    u.effect.invalidate |= admission.retry as u8;
                    return u;
                }
            }
            if !gesture.held && !gesture.contact && !m.state.interest(input.now_ms).due(&input) {
                return Default::default();
            }
            f.long_confirm = gesture.held.into();
            f.long_touch = gesture.contact.into();
            let alt = gesture.contact || input.swipe == model::SWIPE_LEFT;
            if input.touch_flags != 0 || alt {
                let (x, y) = if alt {
                    (gesture.x, gesture.y)
                } else {
                    (input.touch_x, input.touch_y)
                };
                if let Some(h) = m.hits().and_then(|hits| hits.hit(x, y)) {
                    input.action = h.action;
                    input.value = h.value
                } else {
                    f.long_touch = 0
                }
            }
            m.state.update_bound(input, f, pins)
        });
        if update.haptic != 0 {
            unsafe { (a.runtime.touch_feedback)(f.long_touch) }
        }
        self.apply(update.effect)
    }
    fn render(&self, _: &mut abi::RenderToken) -> bool {
        if self.retry.get() != Retry::Idle {
            return false;
        }
        unsafe { paint::render(self) }
    }
    fn exit(&self) {
        unsafe {
            (*self.frame.get()).exit(&mut *self.shelf.get(), &*self.snapshot.get());
        }
        self.lock().with(|m| m.close());
        log(b"Exiting activity: Library")
    }
    fn take_result(&self) -> ActivityResult {
        ActivityResult::Closed
    }
    fn failed_push(&self) {
        if matches!(
            self.pending.take(),
            Some(Pending::Delete(_) | Pending::Remove(_, true))
        ) {
            let _guard = current().render_lock();
            self.open(unsafe { &mut *self.shelf.get() }, false);
        }
    }
    fn returned(&self, a: &App, result: ActivityResult) {
        self.suppress(false);
        let guard = a.render_lock();
        let s = unsafe { &mut *self.shelf.get() };
        match (self.pending.take(), result) {
            (Some(Pending::Search), ActivityResult::Keyboard(Some(k))) => {
                let Some(text) = k.text() else { return };
                if s.query.assign(text).is_err() {
                    return;
                }
                let mut state = self.lock().with(|m| m.state);
                s.filter(&mut state);
                state.query_loaded(s.filtered.len() as u16);
                self.commit(s, state);
                a.request(false)
            }
            (Some(Pending::Remove(path, open)), ActivityResult::Dialog(r)) => {
                if open {
                    self.open(s, false);
                }
                if matches!(r, Some(dialog::Result::Confirmed(_))) && recent::remove(path.bytes()) {
                    let mut state = self.lock().with(|m| m.state);
                    s.resolve(&state);
                    state.revealed = -1;
                    state.rebuilt(s.facts(&state).count);
                    self.commit(s, state);
                }
            }
            (Some(Pending::Delete(path)), ActivityResult::Dialog(r)) => {
                if !matches!(r, Some(dialog::Result::Confirmed(_))) {
                    self.open(s, false);
                    return;
                }
                if let Some(mut cache) = device::cache_path(path.bytes()) {
                    unsafe {
                        xp_library_list_remove(
                            path.wire(),
                            ptr::from_mut(&mut cache).cast(),
                            cache.wire(),
                        );
                    }
                }
                if self.rebuild(s) {
                    self.reset(s);
                    drop(guard);
                    self.lock().with(|m| m.state.revealed = -1);
                    a.request(true);
                }
            }
            _ => {}
        }
    }
}

#[cfg(all(feature = "serial-control", not(feature = "app-test")))]
impl crate::app::ControlScreen for Screen {
    fn control_screen(&self) -> crate::app::session_name::Screen {
        crate::app::session_name::Screen::Library
    }
}
