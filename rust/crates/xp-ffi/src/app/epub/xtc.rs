//! XTC has a page index and a one-past-last end screen. Its only pushed
//! reader child is the chapter picker. The application retains the book
//! until the child has handed back its page and the last replay has detached.
use super::{abi, app_abi as wire, book_owner::log, input_ports, stores, Text};
use crate::app::{self, home_books::Xtc, stable_owner, App, ModelCell, Owner};
use crate::xtc_owner::{self, abi::XpXtcView};
use core::{cell::OnceCell, ffi::c_void, mem::MaybeUninit, ptr::NonNull};
use xp_core::{
    book::{cache_key, residual},
    book_io::xtc_reader::XpXtcChapterRow,
    i18n::ids::*,
};
use xp_ui::{
    app::{Services, Transition},
    boot::XtcState,
    reader::{self, base::Model, input, values, SKIP_HOLD_MS},
};
mod chapters;
mod page;
pub(in crate::app) use chapters::Chapters;

struct Book {
    parser: Xtc,
    cache: Text,
    pages: u32,
    title: wire::Text,
    author: wire::Text,
}

impl Book {
    // The file and lazy chapter table are serialized by the render lock.
    // Metadata is immutable from open to close, including during lazy loads.
    unsafe fn view(parser: &Xtc, chapters: bool) -> XpXtcView {
        let mut result = MaybeUninit::uninit();
        xtc_owner::xp_xtc_owner_view(parser.owner, chapters, result.as_mut_ptr());
        result.assume_init()
    }

    fn open(app: &App, path: &Text) -> Option<Self> {
        let hash = unsafe { (app.epub.native_path_hash)(path.wire()) };
        let mut cache = Text::default();
        cache
            .assign_parts(&[
                b"/.crosspoint",
                cache_key::key(hash, true, &mut [0; cache_key::MAX_LEN]),
            ])
            .ok()?;
        let parser = Xtc::open(app.resources, path.bytes())?;
        let pages = parser.pages();
        let view = unsafe { Self::view(&parser, false) };
        let title = if view.title_len == 0 {
            wire::Text::from_bytes(residual::xtc_title(path.bytes()))
        } else {
            wire::Text {
                data: view.title,
                len: view.title_len,
            }
        };
        let author = wire::Text {
            data: view.author,
            len: view.author_len,
        };
        unsafe {
            if (app.resources.path_exists)(cache.wire()) == 0 {
                (app.epub.path_mkdir)(wire::Text::from_terminated(b"/.crosspoint\0"));
                (app.epub.path_mkdir)(cache.wire());
            }
        }
        Some(Self {
            parser,
            cache,
            pages,
            title,
            author,
        })
    }

    unsafe fn chapters(&self) -> &[XpXtcChapterRow] {
        if !(*Self::view(&self.parser, false).state).has_chapters.get() {
            return &[];
        }
        let v = Self::view(&self.parser, true);
        if v.chapter_count == 0 {
            return &[];
        }
        core::slice::from_raw_parts(v.chapters, v.chapter_count)
    }
}

#[derive(Default)]
struct State {
    base: Model,
    pages: xp_ui::xtc::Pages,
    end: Option<NonNull<c_void>>,
    ready: bool,
    accepts_remote_input: bool,
}
pub(in crate::app) struct Session {
    path: Text,
    book: OnceCell<Book>,
    state: ModelCell<State>,
    #[cfg(all(
        feature = "display-uc8253",
        not(feature = "reader-strips"),
        target_os = "none"
    ))]
    displayed: core::cell::UnsafeCell<page::Displayed>,
}

fn activity(app: &App, name: &[u8]) {
    unsafe {
        app.epub.log_line(
            0,
            wire::Text::from_bytes(b"ACT"),
            wire::Text::from_bytes(name),
        )
    }
}
fn settings(app: &App) -> abi::XpEpubSettings {
    unsafe { app.epub.settings(app.resources.font_owner, false) }
}
fn frequency(app: &App) -> i32 {
    crate::settings::xp_setting_refresh(settings(app).refresh_frequency)
}
fn finish(app: &App) {
    app.input.borrow_mut().reset();
    app.navigation.queue(Transition::Pop);
}

impl Session {
    #[inline(never)]
    pub(in crate::app) fn create(bytes: &[u8], fast: bool) -> Option<Owner> {
        let app = app::app()?;
        let path = Text::copy(bytes).ok()?;
        let base = Model::new(fast, if fast { frequency(app) } else { 0 });
        let session = unsafe {
            stable_owner::allocate(|p: *mut Self| {
                core::ptr::addr_of_mut!((*p).path).write(path);
                core::ptr::addr_of_mut!((*p).book).write(OnceCell::new());
                core::ptr::addr_of_mut!((*p).state).write(ModelCell::new(
                    State {
                        base,
                        ..Default::default()
                    },
                    app.runtime,
                ));
                #[cfg(all(
                    feature = "display-uc8253",
                    not(feature = "reader-strips"),
                    target_os = "none"
                ))]
                core::ptr::addr_of_mut!((*p).displayed)
                    .write(core::cell::UnsafeCell::new(page::Displayed::default()));
            })
        }?;
        Some(Owner::Xtc(session.into()))
    }

    fn log_heap(&self, app: &App, stage: &str) {
        let mut heap = MaybeUninit::uninit();
        let h = unsafe {
            (app.epub.heap_snapshot)(heap.as_mut_ptr());
            heap.assume_init()
        };
        log::message(
            app.epub,
            2,
            b"MEM",
            format_args!(
                "reader {}: free={} max_block={}",
                stage, h.free_bytes, h.largest_block
            ),
        );
    }

    #[inline(never)]
    pub(in crate::app) fn enter(&self, app: &App) {
        activity(app, b"Entering activity: XtcReader");
        self.log_heap(app, "enter");
        unsafe {
            if (app.resources.path_exists)(self.path.wire()) == 0 {
                log::with_tail(
                    app.epub,
                    1,
                    b"READER",
                    format_args!("File does not exist: "),
                    &[self.path.bytes()],
                );
                finish(app);
                return;
            }
            if (app.epub.state_open_path)().len != 0 {
                (app.epub.state_set_open_path)(wire::Text::from_terminated(b"\0"));
                stores::save_state(app.epub);
            }
            {
                let _guard = app.render_lock();
                #[cfg(feature = "sd-font-catalog")]
                super::settings::ensure_reader_fonts(app.epub, app.resources);
                #[cfg(not(feature = "sd-font-catalog"))]
                (app.epub.fonts_ensure_loaded)();
            }
            (app.epub.render_orientation)(0);
        }
        let Some(book) = Book::open(app, &self.path) else {
            log::message(app.epub, 1, b"XTR", format_args!("Failed to load XTC"));
            finish(app);
            return;
        };
        let mut page = XtcState::default();
        let loaded =
            unsafe { (page::XP_XTC_PHYSICAL.read_progress)(book.cache.wire(), &mut page.page) };
        let pages = xp_ui::xtc::Pages::restored(page, book.pages);
        if loaded {
            log::message(
                app.epub,
                0,
                b"XTC",
                format_args!(
                    "Loaded progress: page {}/{}",
                    pages.current.page + 1,
                    book.pages
                ),
            );
        }
        assert!(self.book.set(book).is_ok());
        self.state.with(|s| {
            s.pages = pages;
            s.ready = true;
        });
        app.request(false);
    }

    fn remember(&self, app: &App) {
        if !self.state.with(|s| {
            s.base.page_rendered != 0 && core::mem::replace(&mut s.base.book_remembered, 1) == 0
        }) {
            return;
        }
        let Some(book) = self.book.get() else { return };
        unsafe {
            (app.epub.state_set_open_path)(self.path.wire());
            stores::save_state(app.epub);
            let mut cover = Text::default();
            if cover
                .assign_parts(&[book.cache.bytes(), b"/thumb_[HEIGHT].bmp"])
                .is_ok()
            {
                stores::add(
                    app.epub,
                    app.resources,
                    &wire::Book {
                        path: self.path.wire(),
                        title: book.title,
                        author: book.author,
                        cover: cover.wire(),
                    },
                );
            }
            app.epub.emit_open(self.path.wire());
        }
    }

    #[inline(never)]
    pub(in crate::app) fn flush(&self) {
        let app = app::app().unwrap();
        let s = self.state.with(|s| s.base.session);
        if s.worthy() {
            unsafe extern "C" {
                fn xp_reader_history(
                    path: wire::Text,
                    title: wire::Text,
                    start: i64,
                    chip: bool,
                    seconds: u32,
                    from: u16,
                    to: u16,
                );
            }
            unsafe {
                xp_reader_history(
                    self.path.wire(),
                    self.book.get().unwrap().title,
                    s.start_epoch,
                    s.start_chip != 0,
                    s.duration,
                    s.start_progress,
                    s.end_progress,
                );
                if app.epub.has_session_subscriber() != 0 {
                    if let Some(id) = super::book_owner::document::calculate(app.epub, &self.path) {
                        let bytes = id.wire().bytes().unwrap_or_default();
                        if bytes.len() == 32
                            && bytes.iter().all(|b| matches!(b,b'0'..=b'9'|b'a'..=b'f'))
                        {
                            app.epub.emit_session(
                                self.path.wire(),
                                id.wire(),
                                &abi::XpEpubSessionEvent {
                                    start_time: s.start_epoch,
                                    end_time: if s.start_epoch > 0 {
                                        s.start_epoch.wrapping_add(i64::from(s.duration))
                                    } else {
                                        0
                                    },
                                    duration_seconds: s.duration,
                                    start_progress: s.start_progress,
                                    end_progress: s.end_progress,
                                },
                            );
                        }
                    }
                }
            }
        }
        self.state.with(|s| s.base.session = Default::default());
    }

    #[inline(never)]
    pub(in crate::app) fn exit(&self, app: &App) {
        activity(app, b"Exiting activity: XtcReader");
        self.remember(app);
        unsafe { app.epub.font_release(app.resources.font_owner) };
        self.log_heap(app, "exit");
        self.flush();
        unsafe {
            if app.epub.has_exit_subscriber() != 0 {
                let info = self.screenshot();
                app.epub.emit_exit(
                    self.path.wire(),
                    info.progress_percent,
                    info.end_progress_percent,
                );
            }
            (app.epub.render_orientation)(0);
            (app.epub.state_reset_reader_count)();
            stores::save_state(app.epub);
        }
        self.close_end(app);
        self.forget_page();
    }

    fn close_end(&self, app: &App) {
        if let Some(end) = self.state.with(|s| {
            s.base.end_ready = 0;
            s.end.take()
        }) {
            #[cfg(all(
                feature = "display-uc8253",
                target_os = "none",
                not(feature = "simple-band-compare")
            ))]
            super::children::end::handoff(end, app.resources, app.epub);
            unsafe { (app.epub.end_close)(end.as_ptr()) };
        }
    }

    fn page(&self) -> u32 {
        self.state.with(|s| s.pages.current.page)
    }

    pub(in crate::app) fn screenshot(&self) -> wire::Screenshot {
        let mut page = self.page();
        let mut info = wire::Screenshot {
            reader_type: 3,
            spine: -1,
            ..app::EMPTY_SCREENSHOT
        };
        if let Some(book) = self.book.get() {
            for (out, &b) in info.title[..63]
                .iter_mut()
                .zip(unsafe { book.title.bytes() }.unwrap_or_default())
            {
                *out = b as _;
            }
            info.total_pages = book.pages as i32;
            if book.pages != 0 {
                page = page.min(book.pages - 1);
            }
            info.progress_percent = residual::xtc_progress(true, page, book.pages).into();
            info.end_progress_percent = info.progress_percent;
        }
        info.current_page = page.wrapping_add(1) as i32;
        info
    }

    pub(in crate::app) fn facts(&self, input: bool) -> wire::LegacyFacts {
        wire::LegacyFacts {
            kind: 255,
            reader: 1,
            remote_input: self.state.with(|s| u8::from(s.accepts_remote_input)),
            prevent_sleep: 0,
            exclusive_storage: 0,
            skip_delay: 0,
            input_over_page: u8::from(input && self.menu().is_some()),
        }
    }
    fn menu(&self) -> Option<NonNull<c_void>> {
        let pages = self.book.get()?.pages;
        let end = self.state.with(|s| {
            if s.pages.current.page >= pages && s.base.end_ready != 0 {
                s.end
            } else {
                None
            }
        })?;
        (unsafe { (app::app()?.epub.end_menu_active)(end.as_ptr()) } != 0).then_some(end)
    }
    pub(in crate::app) fn force_refresh(&self) -> bool {
        self.state.with(|s| s.base.force_refresh());
        app::request_update();
        true
    }
    pub(in crate::app) fn jump(&self, page: u32) {
        self.state.with(|s| s.pages.current.page = page);
        app::request_update();
    }
    fn turn(&self, amount: i32, skip: bool) -> bool {
        let Some(book) = self.book.get() else {
            return false;
        };
        self.state.with(|s| s.pages.turn(book.pages, amount, skip))
    }
    pub(in crate::app) fn remote(&self, forward: bool, chapter: bool) -> bool {
        let mut facts = MaybeUninit::uninit();
        (unsafe {
            app::app().unwrap().epub.input_facts(facts.as_mut_ptr());
            facts.assume_init().remote_click == 0
        }) && self.turn(if forward { 1 } else { -1 }, chapter)
    }

    #[inline(never)]
    fn end_input(&self, app: &App, book: &Book, end: NonNull<c_void>) -> bool {
        use abi::{EndPhase, XpEpubEndInput};
        let mut input = MaybeUninit::uninit();
        let mut frame = MaybeUninit::<XpEpubEndInput>::uninit();
        let p = frame.as_mut_ptr();
        let loan = app.epub.end_input;
        unsafe {
            app.epub.input_snapshot(input.as_mut_ptr());
            loan(end.as_ptr(), EndPhase::Lock, p);
            (*p).result = (*p).loan.update(input.assume_init());
            loan(end.as_ptr(), EndPhase::Finish, p);
            let handled = match u32::from((*p).result.action) {
                values::END_OPEN_BOOK => {
                    app.navigate(wire::Launch::new(
                        wire::READER,
                        wire::LaunchPayload::Reader(wire::ReaderLaunch {
                            path: (*p).path,
                            fast_initial: 0,
                        }),
                    ));
                    true
                }
                values::END_GO_HOME => {
                    app.go_home(0, false);
                    true
                }
                values::END_LAST_PAGE => {
                    self.jump(book.pages.saturating_sub(1));
                    true
                }
                values::END_REDRAW => {
                    app.request(false);
                    true
                }
                _ => false,
            };
            loan(end.as_ptr(), EndPhase::Release, p);
            handled
        }
    }

    #[inline(never)]
    pub(in crate::app) fn input(&self, app: &App) {
        self.remember(app);
        let Some(book) = self.book.get() else { return };
        if self
            .state
            .with(|s| s.pages.current.page < book.pages && s.base.end_ready != 0)
        {
            let _guard = app.render_lock();
            self.close_end(app);
        }
        if let Some(end) = self.menu() {
            if self.end_input(app, book, end) {
                return;
            }
        }
        let services = input_ports::mapped(unsafe { &*(app.epub.input_sources)() });
        let prefs = settings(app);
        let mut geo = MaybeUninit::uninit();
        let geo = unsafe {
            (app.epub.render_geometry)(geo.as_mut_ptr());
            geo.assume_init()
        };
        let gesture = if prefs.touch_controls == 0 && prefs.show_menu == 1 {
            0
        } else {
            prefs.show_menu
        };
        let tapped = unsafe { input::menu(services, gesture, geo.width, geo.height) };
        let released = |button| unsafe {
            (services.button.unwrap())(
                services.context,
                button,
                input::ButtonQuery::Release as u8,
                0,
            ) != 0
        };
        if (released(xp_ui::model::CONFIRM) || released(xp_ui::model::BACK) || tapped)
            && self.state.with(|s| s.pages.retry())
        {
            app.request(false);
            return;
        }
        if released(xp_ui::model::CONFIRM) || tapped {
            self.open_chapters(app, book, tapped);
            return;
        }
        match unsafe { input::back(services, prefs.back_to_browser != 0) } {
            1 => {
                // Keep the prefix the reader opened if a damaged library index contains a NUL.
                let path = self
                    .path
                    .bytes()
                    .split(|&b| b == 0)
                    .next()
                    .unwrap_or_default();
                app.navigate(wire::Launch::new(
                    wire::FILES,
                    wire::LaunchPayload::Files(wire::Text::from_bytes(path)),
                ));
                return;
            }
            2 => {
                app.go_home(0, false);
                return;
            }
            _ => {}
        }
        let config = input::Config {
            long_press: prefs.long_button,
            short_power: prefs.short_power,
            tilt: prefs.tilt,
            touch_controls: prefs.touch_controls,
            next_gesture: prefs.page_gesture,
            prev_gesture: prefs.previous_gesture,
            menu_gesture: prefs.show_menu,
            back_short_browser: prefs.back_to_browser,
        };
        let touch = unsafe { input::touch(services, config, geo.width, geo.height, false) };
        let buttons = unsafe { input::buttons(services, config) };
        let prev = buttons.prev != 0 || touch.prev != 0;
        let next = buttons.next != 0 || touch.next != 0;
        if !prev && !next {
            return;
        }
        if self.page() >= book.pages {
            if self.menu().is_none() {
                if next {
                    app.go_home(0, false);
                } else {
                    self.jump(book.pages.saturating_sub(1));
                }
            }
            return;
        }
        let touched = touch.prev != 0 || touch.next != 0;
        let held = if touched {
            touch.held_ms
        } else {
            unsafe { (services.read.unwrap())(services.context, input::Query::HeldMs as u8) }
        };
        let skip = buttons.from_tilt == 0
            && u32::from(prefs.long_button) == values::LONG_BUTTON_SKIP
            && held >= SKIP_HOLD_MS;
        let amount = if skip { 10 } else { 1 };
        let changed = self.turn(if prev { -amount } else { amount }, skip);
        self.state
            .with(|s| s.base.session.note(!skip && !prev, changed));
        if changed && touched {
            unsafe { (app.runtime.touch_feedback)(u8::from(skip)) };
        }
        app.request(false);
    }

    #[inline(never)]
    pub(in crate::app) fn render(&self) -> bool {
        let Some((mut frame, page)) = self.state.with(|s| {
            s.ready
                .then(|| (s.base.begin_render(), s.pages.current.page))
        }) else {
            return false;
        };
        let app = app::app().unwrap();
        let book = self.book.get().unwrap();
        if page >= book.pages {
            self.render_end(app, &mut frame);
            self.mark(&mut frame);
        } else {
            self.render_page(app, book, page, &mut frame);
        }
        unsafe extern "C" {
            fn xp_reader_clock(chip: *mut bool) -> i64;
        }
        let mut chip = false;
        let epoch = unsafe { xp_reader_clock(&mut chip) };
        frame.session.render(
            unsafe { (app.runtime.now_ms)() },
            epoch,
            self.screenshot().progress_percent * 100,
        );
        frame.session.anchor_chip = u8::from(chip);
        self.state.with(|s| s.base.publish(&frame));
        true
    }
    fn mark(&self, frame: &mut Model) {
        frame.page_rendered = 1;
        self.publish_first_paint();
    }
    fn publish_first_paint(&self) {
        // Enable input now. Model::publish releases remember only after
        // render_page has finished saving progress.
        self.state.with(|s| s.accepts_remote_input = true);
    }
    #[inline(never)]
    fn render_end(&self, app: &App, frame: &mut Model) {
        let end = self.state.with(|s| s.end).or_else(|| {
            let initial = xp_ui::reader_chrome::ListModel::new(0);
            let end = NonNull::new(unsafe { (app.epub.end_open)(&initial) });
            if end.is_none() {
                log::message(
                    app.epub,
                    1,
                    b"READER",
                    format_args!("OOM: EndOfBookOptions"),
                );
            }
            self.state.with(|s| s.end = end);
            end
        });
        page::clear(app);
        if let Some(end) = end {
            unsafe {
                (app.epub.end_load)(
                    end.as_ptr(),
                    self.path.wire(),
                    app.resources.translate(STR_EOB_HOME),
                );
            }
            frame.end_ready = 1;
            self.state.with(|s| s.base.end_ready = 1);
            if super::children::end::present(app.resources, app.epub, end, || page::display(app)) {
                return;
            }
        }
        page::display(app);
    }
}
