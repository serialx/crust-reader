use super::{
    book::with_book_text,
    book_owner::{LoadError, OpenError},
    state::LoadFailure,
    storage::{File, FileMode},
    EpubSession, ResourceAccess, Text,
};
use core::{ffi::c_void, ptr::NonNull};

struct LoadedBook {
    handle: Option<NonNull<c_void>>,
}
impl Drop for LoadedBook {
    fn drop(&mut self) {
        if let Some(book) = self.handle {
            unsafe { super::session_book::close(book) };
        }
    }
}

impl EpubSession {
    pub(super) fn entry_load_book(&self) -> bool {
        #[cfg(feature = "app-test")]
        if let Some(hook) = self.base_hooks {
            let loaded = unsafe { (hook.load)(hook.context) != 0 };
            self.model(|state| state.ready = true);
            return loaded;
        }
        let access = self.entry_resources();
        let loaded = self.load_book(&access, true, self.waiting_for_index_memory());
        #[cfg(all(
            feature = "display-uc8253",
            target_os = "none",
            not(feature = "app-test")
        ))]
        let loaded = if !loaded && self.waiting_for_index_memory() {
            unsafe { self.leaves.font_release(self.resources.font_owner) };
            let loaded = self.load_book(&access, false, true);
            if !loaded && self.waiting_for_index_memory() {
                crate::app::popup::restore_navigation();
            }
            loaded
        } else {
            loaded
        };
        let ready = !self.waiting_for_index_memory();
        self.model(|state| state.ready = ready);
        loaded
    }

    pub(super) fn load_progress<'a>(
        &self,
        access: &'a ResourceAccess<'a>,
    ) -> Option<(File<'a>, bool)> {
        let path = self.cache_path(access, b"/progress.bin")?;
        let file = self.open_file(access, &path, FileMode::Read)?;
        let mut bytes = [0; 10];
        let size = file.read(&mut bytes);
        let mut loaded = false;
        if matches!(size, 4 | 6 | 10) {
            if let Some((progress, sentinel)) =
                xp_ui::reader::progress_decode(&bytes[..size as usize])
            {
                loaded = true;
                self.model(|state| {
                    state.current.spine = i32::from(progress.spine);
                    state.next_page = i32::from(progress.page);
                });
                if sentinel {
                    self.loop_log_parts(
                        0,
                        &[b"Ignoring stale last-page sentinel from progress cache"],
                    );
                }
                self.model(|state| state.cached.spine = state.current.spine);
                self.loop_log(
                    format_args!("Loaded cache: {}, {}", progress.spine, progress.page),
                    &[],
                );
                self.model(|state| {
                    if progress.has_count != 0 {
                        state.cached.pages = i32::from(progress.count);
                    }
                    if progress.has_offset != 0 {
                        state.cached.offset = Some(progress.offset);
                    }
                });
            }
        }
        Some((file, loaded))
    }

    pub(in crate::app) fn waiting_for_index_memory(&self) -> bool {
        #[cfg(all(
            feature = "display-uc8253",
            target_os = "none",
            not(feature = "app-test")
        ))]
        return self.model(|state| matches!(state.failure, LoadFailure::IndexMemory));
        #[cfg(not(all(
            feature = "display-uc8253",
            target_os = "none",
            not(feature = "app-test")
        )))]
        false
    }

    fn index_shortage(&self, indexing: bool) {
        #[cfg(all(
            feature = "display-uc8253",
            target_os = "none",
            not(feature = "app-test")
        ))]
        if indexing {
            use super::render_resources::physical::{Physical, Query};
            if self.leaves.query(Query::UsesBandPath) != 0 {
                self.model(|state| state.failure = LoadFailure::IndexMemory);
            }
        }
        #[cfg(not(all(
            feature = "display-uc8253",
            target_os = "none",
            not(feature = "app-test")
        )))]
        let _ = indexing;
    }

    pub(in crate::app) fn retry_index_input(&self, input: &xp_ui::model::Input) {
        if input.released != 0 || input.touch_flags & xp_ui::model::TOUCH_RELEASED != 0 {
            self.finish_entry_load();
        }
    }

    fn load_book(&self, access: &ResourceAccess<'_>, show_index: bool, indexing: bool) -> bool {
        self.model(|state| state.failure = LoadFailure::None);
        let Some(mut pending) = self
            .book_factory()
            .open(self.path(), self.leaves, self.resources)
        else {
            self.index_shortage(indexing);
            self.loop_log_parts(1, &[b"Failed to allocate EPUB object"]);
            return false;
        };
        let Some(cache) = pending.cache_file() else {
            self.index_shortage(indexing);
            return false;
        };
        let uncached = unsafe { (self.resources.path_exists)(cache.wire()) } == 0;
        drop(cache);
        if uncached && show_index {
            self.disable_fast_initial_refresh();
            unsafe {
                let label = self.resources.translate(xp_core::i18n::ids::STR_INDEXING);
                self.resources.popup_draw(label);
            }
        }
        // The pending path is moved into the loaded owner, or restored on failure.
        let mut path = unsafe { core::mem::take(&mut *self.path.get()) };
        let result = {
            let _loan = if uncached {
                Some(super::section_owner::FramebufferLoan::new(
                    self.leaves.framebuffer_lend,
                    self.leaves.framebuffer_restore,
                ))
            } else {
                None
            };
            pending.load(
                &mut path,
                self.resources,
                self.leaves,
                self.runtime.now_ms,
                self.settings(false).embedded_style == 0,
            )
        };
        unsafe { *self.path.get() = path };
        let book = match result {
            Ok(book) => book,
            Err(error) => {
                let error = pending.error(error);
                let bytes = match &error {
                    LoadError::Protection(OpenError::Message(message)) => message.bytes(),
                    _ => b"",
                };
                let failure = match bytes {
                    b"" if matches!(error, LoadError::Protection(OpenError::ScanMemory)) => {
                        LoadFailure::Memory
                    }
                    b"" => LoadFailure::None,
                    b"access expired" => LoadFailure::Expired,
                    b"loan date unverified" => LoadFailure::Unverified,
                    _ => LoadFailure::Protected,
                };
                self.model(|state| state.failure = failure);
                if matches!(
                    error,
                    LoadError::OutOfMemory | LoadError::Protection(OpenError::OutOfMemory)
                ) {
                    self.index_shortage(indexing || uncached);
                }
                self.loop_log_parts(
                    1,
                    &[
                        b"Failed to load EPUB",
                        if bytes.is_empty() { b"" } else { b": " },
                        bytes,
                    ],
                );
                return false;
            }
        };
        #[cfg(all(
            feature = "display-uc8253",
            target_os = "none",
            not(feature = "app-test")
        ))]
        if uncached || indexing {
            crate::app::popup::book_index_complete();
        }
        let mut loaded = LoadedBook { handle: Some(book) };
        if !unsafe { super::session_book::bind_images(book, self.leaves) } {
            unsafe { *self.path.get() = super::session_book::take_path(book) };
            self.index_shortage(indexing || uncached);
            self.loop_log_parts(1, &[b"Failed to allocate EPUB object"]);
            return false;
        }
        assert!(self.book(access).is_none());
        self.set_book(access, loaded.handle.take());
        self.model(|state| state.facts.book = true);
        unsafe { super::session_book::setup_cache(book.as_ptr()) };
        // Keep this file alive through all three restoration calls.
        let progress_file = self.load_progress(access);
        if !matches!(progress_file, Some((_, true))) && self.model(|state| state.current.spine == 0)
        {
            match unsafe { (super::session_book::text_reference)(book.as_ptr()) } {
                Some(reference) if reference != 0 => {
                    self.model(|state| {
                        state.current.spine = reference;
                        state.cached.offset = None;
                    });
                    self.loop_log(
                        format_args!(
                            "Opened for first time, navigating to text reference at index {reference}"
                        ),
                        &[],
                    );
                }
                None => {
                    // This optional navigation must not prevent opening the restored position.
                    self.loop_log_parts(1, &[b"Failed to read EPUB text-reference row"]);
                }
                Some(_) => {}
            }
        }
        self.load_links(access);
        self.load_cached_bookmarks(access);
        if !self.load_clippings(book) {
            with_book_text(book, super::session_book::path, |path| {
                self.loop_log_at(
                    1,
                    b"CLIP",
                    &[
                        b"Failed to load clippings for ",
                        unsafe { path.bytes() }.unwrap_or_default(),
                    ],
                );
            });
        }
        true
    }

    pub(super) fn drop_book(&self, access: &ResourceAccess<'_>) {
        let book = self.take_book(access);
        self.model(|state| {
            state.facts.book = false;
            state.facts.spine_count = 0;
            state.partial_start_failed = false;
        });
        if let Some(book) = book {
            unsafe {
                *self.path.get() = super::session_book::take_path(book);
                super::session_book::close(book)
            };
        }
    }

    pub(super) fn teardown_book(&self, access: &ResourceAccess<'_>) {
        self.set_book_extractor(access, None);
        self.settle_overlay_refresh(access);
        self.discard_overlay_page(access);
        if self.model(|state| state.facts.radio_released) {
            unsafe { self.leaves.radio_after_paint() };
        }
        if self.model(|state| state.history.depth > 0) && self.book(access).is_some() {
            self.save_links(access);
        }
        self.drop_section(access);
        if let Some(store) = self.clipping_store() {
            store.with(|store| store.unload());
        }
        #[cfg(feature = "app-test")]
        if let super::session_book::Factory::Legacy(services) = self.book_factory {
            if let Some(unloaded) = services.clippings_unload {
                unsafe { unloaded() };
            }
        }
        #[cfg(feature = "app-test")]
        if matches!(self.book_factory, super::session_book::Factory::Reader) {
            if let Some(observe) =
                crate::app::app().and_then(|app| app.clipping_unloaded_observer.get())
            {
                unsafe { observe() };
            }
        }
        let paths = if self.model(|state| state.move_to_read) {
            self.book(access).and_then(|book| {
                let source = Text::receive(|sink, context| unsafe {
                    (super::session_book::path)(book.as_ptr(), sink, context)
                })?;
                let cache = self.book_cache_path(book, b"")?;
                let destination = self.read_folder_destination(&source)?;
                Some((source, cache, destination))
            })
        } else {
            None
        };
        self.drop_book(access);
        if let Some((source, cache, destination)) = paths {
            self.move_to_read_folder(&source, &destination, &cache);
        }
    }
}
