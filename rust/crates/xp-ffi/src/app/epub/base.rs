#[cfg(feature = "app-test")]
use super::book::with_text;
use super::{abi, app_abi, EpubSession, ResourceAccess};
use core::{mem::MaybeUninit, ptr::NonNull};
#[cfg(feature = "app-test")]
use xp_ui::reader::SKIP_HOLD_MS;
use xp_ui::{
    reader::{input, render::Command, values},
    scene::Refresh,
};

impl EpubSession {
    fn log_memory(&self, entering: bool) {
        let mut heap = MaybeUninit::<abi::XpEpubHeap>::uninit();
        unsafe { (self.leaves.heap_snapshot)(heap.as_mut_ptr()) };
        let heap = unsafe { heap.assume_init() };
        self.loop_log_formatted(
            2,
            b"MEM",
            format_args!(
                "reader {}: free={} max_block={}",
                if entering { "enter" } else { "exit" },
                heap.free_bytes,
                heap.largest_block
            ),
            &[],
        );
    }

    fn activity_log(&self, entering: bool) {
        #[cfg(feature = "app-test")]
        if let Some(hook) = self.base_hooks {
            unsafe {
                if entering {
                    (hook.enter)(hook.context);
                } else {
                    (hook.exit)(hook.context);
                }
            }
            return;
        }
        unsafe {
            (self.leaves.log)(
                0,
                app_abi::Text::from_bytes(b"ACT"),
                app_abi::Text::from_bytes(if entering {
                    b"Entering activity: EpubReader"
                } else {
                    b"Exiting activity: EpubReader"
                }),
            )
        };
    }

    #[inline(never)]
    pub(in crate::app) fn enter(&self) {
        self.activity_log(true);
        self.log_memory(true);
        if unsafe { (self.resources.path_exists)(self.path().wire()) } == 0 {
            self.loop_log_at(
                1,
                b"READER",
                &[b"File does not exist: ", self.path().bytes()],
            );
            self.finish();
            return;
        }
        let clear = unsafe { (self.leaves.state_open_path)().len != 0 };
        if clear {
            unsafe {
                (self.leaves.state_set_open_path)(app_abi::Text::from_bytes(&b"\0"[..0]));
                super::stores::save_state(self.leaves);
            }
        }
        {
            let _access = self.lock_resources();
            #[cfg(all(
                feature = "sd-font-catalog",
                feature = "display-uc8253",
                not(feature = "app-test")
            ))]
            unsafe {
                // Retire the previous list's SD bitmaps before EPUB allocates its inflate window.
                let fonts: *const crate::font_registry::Owner =
                    self.resources.font_owner.get().cast();
                for entry in (*fonts).builtin_ui {
                    if entry.id != 0 {
                        crate::font_sd::clear(
                            fonts,
                            entry.id,
                            xp_core::font::runtime::ClearKind::Resident,
                        );
                    }
                }
            }
            #[cfg(feature = "sd-font-catalog")]
            self.ensure_fonts();
            #[cfg(not(feature = "sd-font-catalog"))]
            unsafe {
                (self.leaves.fonts_ensure_loaded)()
            };
        }
        self.apply_reader_initial_orientation();
        self.finish_entry_load();
    }

    pub(super) fn finish_entry_load(&self) {
        if !self.entry_load_book() {
            if !self.waiting_for_index_memory() && !self.handle_load_failure() {
                self.finish();
            }
            return;
        }
        self.request_update();
    }

    pub(super) fn remember_book(&self) {
        #[cfg(feature = "app-test")]
        if let Some(hooks) = self.loop_hooks {
            unsafe { (hooks.remember)(hooks.context) };
            return;
        }
        let remember = self.model(|state| {
            if state.base.remembered || !state.base.rendered {
                return false;
            }
            state.base.remembered = true;
            true
        });
        if !remember {
            return;
        }
        unsafe {
            (self.leaves.state_set_open_path)(self.path().wire());
            super::stores::save_state(self.leaves);
            if let Some(book) = self.loop_book() {
                self.add_recent(book);
            }
            self.leaves.emit_open(self.path().wire());
        }
    }

    pub(in crate::app) fn flush_session(&self) {
        #[cfg(feature = "app-test")]
        if let Some(hooks) = self.child_hooks {
            unsafe { (hooks.flush)(hooks.context) };
            return;
        }
        let (session, worthy) = self.base_session_snapshot();
        #[cfg(not(feature = "app-test"))]
        if worthy {
            let append = |title: app_abi::Text| {
                let Some(id) = super::book_owner::document::history(self.leaves, self.path())
                else {
                    return;
                };
                // SAFETY: with_book_text lends the title for this synchronous append.
                let label = unsafe { title.bytes() }.unwrap_or_default();
                crate::app::exchange::history::append(
                    id.as_ref(),
                    self.path().bytes(),
                    label,
                    session.start_epoch,
                    session.start_chip,
                    session.duration,
                    session.start_progress,
                    session.end_progress,
                );
            };
            if self
                .loop_book()
                .and_then(|book| {
                    super::book::with_book_text(book, super::session_book::title, append)
                })
                .is_none()
            {
                append(app_abi::Text::from_bytes(b""));
            }
        }
        if !worthy || unsafe { self.leaves.has_session_subscriber() } == 0 {
            self.reset_session();
            return;
        }
        let emit = |document: app_abi::Text| {
            let bytes = unsafe { document.bytes() }.unwrap_or_default();
            if bytes.len() == 32
                && bytes
                    .iter()
                    .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
            {
                let event = abi::XpEpubSessionEvent {
                    start_time: session.start_epoch,
                    end_time: session
                        .start_epoch
                        .wrapping_add(i64::from(session.duration)),
                    duration_seconds: session.duration,
                    start_progress: session.start_progress,
                    end_progress: session.end_progress,
                };
                unsafe {
                    self.leaves
                        .emit_session(self.path().wire(), document, &event)
                };
            }
            // Keep the document bytes alive through emission and reset.
            self.reset_session();
        };
        #[cfg(feature = "app-test")]
        let consumed = with_text(
            |sink, context| unsafe { (self.leaves.document_id)(self.path().wire(), sink, context) },
            emit,
        );
        #[cfg(not(feature = "app-test"))]
        let consumed = super::book_owner::document::calculate(self.leaves, self.path())
            .map(|document| emit(document.wire()));
        if consumed.is_none() {
            self.reset_session();
        }
    }

    pub(super) fn exit(&self, access: &ResourceAccess<'_>) {
        #[cfg(all(
            feature = "display-uc8253",
            not(feature = "reader-strips"),
            target_os = "none",
            not(feature = "app-test")
        ))]
        unsafe {
            use crate::page_render::images::resident::history;
            history::publish(0, history::Fingerprints::Empty);
            super::render::pages::close(self);
        }
        self.activity_log(false);
        self.remember_book();
        unsafe { self.leaves.font_release(self.resources.font_owner) };
        self.log_memory(false);
        self.flush_session();
        if unsafe { self.leaves.has_exit_subscriber() } != 0 {
            let (percent, end_percent) = self.base_exit_progress();
            unsafe {
                self.leaves
                    .emit_exit(self.path().wire(), percent, end_percent)
            };
        }
        unsafe {
            (self.leaves.render_orientation)(0);
            (self.leaves.state_reset_reader_count)();
            super::stores::save_state(self.leaves);
        }
        self.drop_end_options(access);
        self.model(|state| state.base.end_ready = false);
    }

    fn base_exit_progress(&self) -> (i32, i32) {
        #[cfg(feature = "app-test")]
        if let Some(hook) = self.base_hooks {
            return (unsafe { (hook.percent)(hook.context) }, 0);
        }
        let info = self.screenshot_info();
        (info.progress_percent, info.end_progress_percent)
    }

    fn base_session_snapshot(&self) -> (super::state::SessionAccounting, bool) {
        #[cfg(feature = "app-test")]
        if let Some(hook) = self.base_hooks {
            let wire = unsafe { (hook.snapshot)(hook.context) };
            let worthy = unsafe { (hook.worthy)(hook.context) != 0 };
            return (super::state::SessionAccounting::from(&wire), worthy);
        }
        let session = self.snapshot_session();
        (session, session.worthy())
    }

    fn drop_end_options(&self, access: &ResourceAccess<'_>) {
        if let Some(end) = self.take_end_options(access) {
            #[cfg(all(
                feature = "display-uc8253",
                target_os = "none",
                not(feature = "simple-band-compare")
            ))]
            super::children::end::handoff(end, self.resources, self.leaves);
            unsafe { (self.leaves.end_close)(end.as_ptr()) };
        }
    }

    pub(super) fn clear_end_options(&self) {
        #[cfg(feature = "app-test")]
        if let Some(hooks) = self.loop_hooks {
            unsafe { (hooks.clear_end)(hooks.context) };
            return;
        }
        if self.is_at_end() || !self.model(|state| state.base.end_ready) {
            return;
        }
        let access = self.lock_resources();
        self.model(|state| state.base.end_ready = false);
        self.drop_end_options(&access);
    }

    fn open_reader_path(&self, path: app_abi::Text) {
        #[cfg(feature = "app-test")]
        if let Some(hook) = self.base_hooks {
            unsafe { (hook.navigate)(hook.context, path) };
            return;
        }
        let app = super::super::app().expect("application initialized");
        app.navigate(app_abi::Launch::new(
            app_abi::READER,
            app_abi::LaunchPayload::Reader(app_abi::ReaderLaunch {
                path,
                fast_initial: 0,
            }),
        ));
    }

    pub(super) fn go_home(&self) {
        #[cfg(feature = "app-test")]
        if let Some(hooks) = self.menu_hooks {
            unsafe { (hooks.home)(hooks.context) };
            return;
        }
        #[cfg(feature = "app-test")]
        if let Some(hook) = self.base_hooks {
            unsafe { (hook.home)(hook.context) };
            return;
        }
        let app = super::super::app().expect("application initialized");
        app.go_home(0, false);
    }

    pub(super) fn input_config(&self) -> input::Config {
        let settings = self.settings(false);
        input::Config {
            long_press: settings.long_button,
            short_power: settings.short_power,
            tilt: settings.tilt,
            touch_controls: settings.touch_controls,
            next_gesture: settings.page_gesture,
            prev_gesture: settings.previous_gesture,
            menu_gesture: settings.show_menu,
            back_short_browser: settings.back_to_browser,
        }
    }

    #[cfg(feature = "app-test")]
    pub(super) fn touch_turn(&self) -> input::Turn {
        #[cfg(feature = "app-test")]
        if let Some(hook) = self.base_hooks {
            return unsafe { (hook.touch)(hook.context) };
        }
        let mut geometry = MaybeUninit::<abi::XpEpubGeometry>::uninit();
        unsafe { (self.leaves.render_geometry)(geometry.as_mut_ptr()) };
        let geometry = unsafe { geometry.assume_init() };
        unsafe {
            input::touch(
                self.input_services(),
                self.input_config(),
                geometry.width,
                geometry.height,
                false,
            )
        }
    }

    pub(super) fn button_turn(&self) -> input::Turn {
        #[cfg(feature = "app-test")]
        if let Some(hook) = self.base_hooks {
            return unsafe { (hook.buttons)(hook.context) };
        }
        unsafe { input::buttons(self.input_services(), self.input_config()) }
    }

    pub(super) fn open_reader_files(&self) {
        let app = super::super::app().expect("application initialized");
        app.navigate(app_abi::Launch::new(
            app_abi::FILES,
            app_abi::LaunchPayload::Files(self.path().wire()),
        ));
    }

    pub(super) fn handle_back(&self) -> bool {
        #[cfg(feature = "app-test")]
        if let Some(hook) = self.base_hooks {
            return unsafe { (hook.back)(hook.context) != 0 };
        }
        match unsafe {
            input::back(
                self.input_services(),
                self.settings(false).back_to_browser != 0,
            )
        } {
            1 => {
                self.open_reader_files();
                true
            }
            2 => {
                self.go_home();
                true
            }
            _ => false,
        }
    }

    #[inline(never)]
    #[cfg(feature = "app-test")]
    pub(super) fn loop_base(&self) {
        self.remember_book();
        self.clear_end_options();
        if self.handle_end_menu(false) || self.format_input() || self.handle_back() {
            return;
        }
        let touch = self.touch_turn();
        let buttons = self.button_turn();
        let previous = buttons.prev != 0 || touch.prev != 0;
        let next = buttons.next != 0 || touch.next != 0;
        if !previous && !next {
            return;
        }
        if self.handle_end_turn(previous, next) {
            return;
        }
        let touched = touch.prev != 0 || touch.next != 0;
        let held = if touched {
            touch.held_ms
        } else {
            let services = self.input_services();
            unsafe {
                services.read.expect("reader input")(services.context, input::Query::HeldMs as u8)
            }
        };
        let skip = buttons.from_tilt == 0
            && u32::from(self.settings(false).long_button) == values::LONG_BUTTON_SKIP
            && held >= SKIP_HOLD_MS;
        let changed = if skip {
            self.skip_pages(if previous { -10 } else { 10 })
        } else {
            self.page_turn(!previous)
        };
        self.note_page_turn(!skip && !previous, changed);
        if changed && touched {
            unsafe { (self.runtime.touch_feedback)(u8::from(skip)) };
        }
        self.request_update();
    }

    #[cfg(feature = "app-test")]
    fn format_input(&self) -> bool {
        #[cfg(feature = "app-test")]
        if let Some(hook) = self.base_hooks {
            return unsafe { (hook.format)(hook.context) != 0 };
        }
        false
    }

    #[inline(never)]
    pub(super) fn handle_end_menu(&self, suppressed: bool) -> bool {
        #[cfg(feature = "app-test")]
        if let Some(hooks) = self.loop_hooks {
            return unsafe { (hooks.end_menu)(hooks.context) != 0 };
        }
        if suppressed || !self.end_menu_active() {
            return false;
        }
        use abi::EndPhase;
        let end = self.published_end_options().expect("end menu").as_ptr();
        let mut input = MaybeUninit::uninit();
        let mut frame = MaybeUninit::<abi::XpEpubEndInput>::uninit();
        let raw = frame.as_mut_ptr();
        let access = self.leaves.end_input;
        // The published widget lives through dispatch. Lock initializes the loan;
        // finish unlocks before haptics and lends its path until navigation copies it.
        let action = unsafe {
            self.leaves.input_snapshot(input.as_mut_ptr());
            access(end, EndPhase::Lock, raw);
            (*raw).result = (*raw).loan.update(input.assume_init());
            access(end, EndPhase::Finish, raw);
            u32::from((*raw).result.action)
        };
        let handled = match action {
            values::END_OPEN_BOOK => {
                self.open_reader_path(unsafe { (*raw).path });
                true
            }
            values::END_GO_HOME => {
                self.go_home();
                true
            }
            values::END_LAST_PAGE => {
                self.return_from_end();
                self.request_update();
                true
            }
            values::END_REDRAW => {
                self.request_update();
                true
            }
            _ => false,
        };
        unsafe { access(end, EndPhase::Release, raw) };
        handled
    }

    pub(super) fn handle_end_turn(&self, previous: bool, next: bool) -> bool {
        #[cfg(feature = "app-test")]
        if let Some(hooks) = self.loop_hooks {
            return unsafe {
                (hooks.end_turn)(hooks.context, u8::from(previous), u8::from(next)) != 0
            };
        }
        if !self.is_at_end() {
            return false;
        }
        if self.model(|state| state.base.end_ready) {
            let end = self.published_end_options().expect("ready end options");
            if unsafe { (self.leaves.end_menu_active)(end.as_ptr()) } != 0 {
                return true;
            }
        }
        if next {
            self.go_home();
        } else if previous {
            self.return_from_end();
            self.request_update();
        }
        true
    }

    pub(super) fn render_base(&self, access: &ResourceAccess<'_>, render_book: impl FnOnce()) {
        if self.is_at_end() {
            if self.end_options(access).is_none() {
                let initial = xp_ui::reader_chrome::ListModel::new(0);
                // The leaf copies the model before returning the fallible handle.
                let end = NonNull::new(unsafe { (self.leaves.end_open)(&initial) });
                self.set_end_options(access, end);
                if end.is_none() {
                    unsafe {
                        (self.leaves.log)(
                            1,
                            app_abi::Text::from_bytes(b"READER"),
                            app_abi::Text::from_bytes(b"OOM: EndOfBookOptions"),
                        )
                    };
                }
            }
            self.render_operation(access, Command::Clear(255));
            let mut presented = false;
            if let Some(end) = self.end_options(access) {
                let home = unsafe { self.resources.translate(xp_core::i18n::ids::STR_EOB_HOME) };
                unsafe { (self.leaves.end_load)(end.as_ptr(), self.path().wire(), home) };
                self.mark_end_ready(access);
                presented = self.present_end(access, end);
            }
            if !presented {
                self.render_operation(access, Command::Display(Refresh::Fast));
            }
            self.end_rendered();
            self.mark_page_rendered(access);
            self.complete_session(access);
        } else {
            render_book();
            self.complete_session(access);
        }
    }

    pub(in crate::app) fn force_refresh(&self) -> bool {
        self.queue_forced_refresh();
        self.request_update();
        true
    }
}

#[cfg(all(feature = "chapter-test", not(feature = "app-test")))]
pub(super) unsafe fn xp_epub_test_exit_percent(owner: &EpubSession) -> i32 {
    owner.base_exit_progress().0
}
