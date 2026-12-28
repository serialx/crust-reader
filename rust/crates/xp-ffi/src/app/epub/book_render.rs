use super::session_section::{Handle, Section as ReaderSection};
use super::{
    abi, app_abi,
    page::Page,
    state::{Notice, Overlay, TimedNotice},
    EpubSession, ResourceAccess,
};
use core::{ffi::c_void, fmt, mem::MaybeUninit};
use xp_core::i18n::ids;
use xp_ui::{
    reader::{
        render::Command as RenderCommand, BUILD_POPUP_BYTE_THRESHOLD, BUILD_POPUP_DEADLINE_MS,
        BUILD_POPUP_PAGE_THRESHOLD, PARTIAL_REBUILD_START_MARGIN,
    },
    scene::{Command, Rect, Refresh},
};

const FOREGROUND_BUILD_PAGES: i32 = 8;

struct Viewport {
    margins: [i32; 4],
    spec: abi::XpEpubRenderSpec,
}

struct RenderMessage {
    bytes: [u8; 256],
    len: usize,
}
impl RenderMessage {
    fn append(&mut self, value: &[u8]) {
        let count = value.len().min(self.bytes.len() - self.len);
        self.bytes[self.len..self.len + count].copy_from_slice(&value[..count]);
        self.len += count;
    }
}
impl fmt::Write for RenderMessage {
    fn write_str(&mut self, value: &str) -> fmt::Result {
        self.append(value.as_bytes());
        Ok(())
    }
}

pub(super) unsafe extern "C" fn build_popup(context: *mut c_void) {
    let owner = &*context.cast::<EpubSession>();
    let access = owner.borrowed_resources();
    owner.show_build_popup(&access);
}

unsafe extern "C" fn indexing_popup(context: *mut c_void) {
    let owner = &*context.cast::<EpubSession>();
    if owner.overlay_geometry().has_framebuffer != 0 {
        owner.indexing_popup(&owner.borrowed_resources());
    }
}

/// Why no section opened. The caller reports it after the cache reads return.
enum Unopened {
    Section,
    #[cfg(all(
        feature = "display-uc8253",
        not(feature = "reader-strips"),
        not(feature = "app-test")
    ))]
    Held,
    #[cfg(all(
        feature = "display-uc8253",
        not(feature = "reader-strips"),
        not(feature = "app-test")
    ))]
    Cache,
}

impl EpubSession {
    fn reserve_indexing(&self, _access: &ResourceAccess<'_>) -> bool {
        #[cfg(all(
            feature = "display-uc8253",
            not(feature = "reader-strips"),
            not(feature = "app-test")
        ))]
        if self.preserve_page_on_shortage() {
            let section = self.section(_access).expect("chapter before Indexing");
            if !unsafe { ReaderSection::reserve_chapter(section) } {
                unsafe { self.leaves.font_release(self.resources.font_owner) };
                if !unsafe { ReaderSection::reserve_chapter(section) } {
                    self.drop_section(_access);
                    self.hold_page(_access);
                    return false;
                }
            }
        }
        true
    }

    #[cfg(all(
        feature = "display-uc8253",
        not(feature = "reader-strips"),
        not(feature = "app-test")
    ))]
    pub(super) fn hold_page(&self, _access: &ResourceAccess<'_>) {
        let (_has_page, _previous) = self
            .with_recovery(|state, saved| {
                saved.retry_position = Some(state.current);
                saved.retry_gesture = false;
                if let Some(committed) = saved.committed_position {
                    state.current = committed;
                }
                state.retry_render = true;
                state.auto_turn = false;
                state.manual_turn = 0;
                state.manual_touch = false;
                state.build_popup = false;
                (saved.committed_position.is_some(), saved.before_indexing)
            })
            .unwrap_or_default();
        #[cfg(target_os = "none")]
        if !_has_page {
            crate::app::popup::restore_navigation();
        } else if let Some(previous) = _previous {
            let history = self.page_resources(_access);
            if let Some(mut receipt) = history.receipt() {
                let visible = receipt;
                receipt.messages = previous.messages;
                receipt.progress = previous.progress;
                if unsafe { self.repaint_committed(_access, receipt) } {
                    self.with_recovery(|_, saved| saved.before_indexing = None);
                } else {
                    history.remember(visible);
                }
            }
        }
    }

    fn chapter_failed(
        &self,
        access: &ResourceAccess<'_>,
        loan: Option<super::section_owner::FramebufferLoan>,
    ) {
        #[cfg(all(
            feature = "display-uc8253",
            not(feature = "reader-strips"),
            not(feature = "app-test")
        ))]
        let memory = self.preserve_page_on_shortage()
            && self
                .section(access)
                .is_some_and(|s| unsafe { s.as_ref().memory_failure });
        self.drop_section(access);
        if let Some(loan) = loan {
            loan.end();
        }
        #[cfg(all(
            feature = "display-uc8253",
            not(feature = "reader-strips"),
            not(feature = "app-test")
        ))]
        if memory {
            self.hold_page(access);
            return;
        }
        self.book_error(access, false);
    }

    #[cfg_attr(not(xp_log_level = "2"), inline(always))]
    fn book_log(&self, severity: u8, text: &[u8]) {
        if unsafe { self.leaves.log_on(severity) } != 0 {
            unsafe {
                self.leaves.log_line(
                    severity,
                    app_abi::Text::from_bytes(b"ERS"),
                    app_abi::Text::from_bytes(text),
                )
            };
        }
    }

    #[cfg_attr(not(xp_log_level = "2"), inline(always))]
    fn book_log_formatted(&self, prefix: &[&[u8]], arguments: fmt::Arguments<'_>) {
        if unsafe { self.leaves.log_on(0) } != 0 {
            self.book_format_log(prefix, arguments);
        }
    }

    // Both this buffer and the native logPrintf frame are charged to render stack.
    #[inline(never)]
    fn book_format_log(&self, prefix: &[&[u8]], arguments: fmt::Arguments<'_>) {
        let mut text = RenderMessage {
            bytes: [0; 256],
            len: 0,
        };
        for part in prefix {
            text.append(part);
        }
        let _ = fmt::write(&mut text, arguments);
        unsafe {
            self.leaves.log_line(
                0,
                app_abi::Text::from_bytes(b"ERS"),
                app_abi::Text::from_bytes(&text.bytes[..text.len]),
            )
        };
    }

    fn book_loan(&self, access: &ResourceAccess<'_>) -> super::section_owner::FramebufferLoan {
        self.check_resources(access);
        super::section_owner::FramebufferLoan::new(
            self.leaves.framebuffer_lend,
            self.leaves.framebuffer_restore,
        )
    }

    #[inline(never)]
    fn book_loading_log(&self, access: &ResourceAccess<'_>) {
        unsafe extern "C" fn receive(context: *mut c_void, item: *const abi::XpEpubSpine) -> u8 {
            let owner = &*context.cast::<EpubSession>();
            let path = (*item).href.bytes().unwrap_or(&[]);
            let spine = owner.model(|state| state.current.spine);
            owner.book_log_formatted(
                &[b"Loading file: ", path],
                format_args!(", index: {}", spine),
            );
            1
        }
        unsafe {
            (super::session_book::spine)(
                self.book(access).unwrap().as_ptr(),
                self.model(|state| state.current.spine),
                receive,
                (self as *const Self).cast_mut().cast(),
            );
        }
    }

    // The four steps below return before a build or an error can draw a popup.
    #[inline(never)]
    fn book_open_section(
        &self,
        access: &ResourceAccess<'_>,
        spec: &abi::XpEpubRenderSpec,
    ) -> Result<(Handle, bool, bool), Unopened> {
        let spine = self.model(|state| state.current.spine);
        let section = unsafe {
            ReaderSection::open(
                self.book(access).unwrap(),
                spine,
                self.resources,
                self.leaves,
            )
        };
        self.set_section(access, section);
        self.publish_section(access);
        let recovering = self.model(|state| {
            let recovering = state.partial_start_failed
                && state.current.spine == state.last_saved.0
                && state.next_page == state.last_saved.1;
            state.partial_start_failed = recovering;
            recovering
        });
        let Some(section) = section else {
            #[cfg(all(
                feature = "display-uc8253",
                not(feature = "reader-strips"),
                not(feature = "app-test")
            ))]
            if self.preserve_page_on_shortage() {
                return Err(Unopened::Held);
            }
            return Err(Unopened::Section);
        };
        let cached = unsafe { ReaderSection::load_cache(section, spec) };
        #[cfg(all(
            feature = "display-uc8253",
            not(feature = "reader-strips"),
            not(feature = "app-test")
        ))]
        if !cached && self.preserve_page_on_shortage() && unsafe { section.as_ref().memory_failure }
        {
            return Err(Unopened::Cache);
        }
        self.publish_section(access);
        if cached {
            self.model(|state| {
                state.cached.pages = 0;
                state.cached.offset = None;
            });
        }
        Ok((section, cached, recovering))
    }

    fn book_unopened(&self, access: &ResourceAccess<'_>, reason: Unopened) {
        match reason {
            Unopened::Section => self.book_error(access, false),
            #[cfg(all(
                feature = "display-uc8253",
                not(feature = "reader-strips"),
                not(feature = "app-test")
            ))]
            Unopened::Held => self.hold_page(access),
            #[cfg(all(
                feature = "display-uc8253",
                not(feature = "reader-strips"),
                not(feature = "app-test")
            ))]
            Unopened::Cache => self.chapter_failed(access, None),
        }
    }

    #[inline(never)]
    fn book_build_popup(
        &self,
        access: &ResourceAccess<'_>,
        section: Handle,
        spine: i32,
        anchor: bool,
        target: i32,
    ) -> bool {
        let book = self.book(access).unwrap().as_ptr();
        let end = unsafe { (super::session_book::cumulative_size)(book, spine) };
        let previous = if spine > 0 {
            unsafe { (super::session_book::cumulative_size)(book, spine - 1) }
        } else {
            Some(0)
        };
        // Size only chooses the popup heuristic; missing it must not stop a build.
        let bytes = end
            .zip(previous)
            .map_or(0, |(end, previous)| end.wrapping_sub(previous));
        let inflate = unsafe { !ReaderSection::html_cached(section) };
        if anchor {
            self.book_anchor(access, false).is_none() && bytes > BUILD_POPUP_BYTE_THRESHOLD
        } else {
            target >= self.book_page_count(access)
                && ((bytes > BUILD_POPUP_BYTE_THRESHOLD && inflate)
                    || target > BUILD_POPUP_PAGE_THRESHOLD)
        }
    }

    #[inline(never)]
    fn book_log_heap(&self) {
        if unsafe { self.leaves.log_on(0) } != 0 {
            let mut heap = MaybeUninit::<abi::XpEpubHeap>::uninit();
            unsafe { (self.leaves.heap_snapshot)(heap.as_mut_ptr()) };
            let heap = unsafe { heap.assume_init() };
            self.book_log_formatted(
                &[],
                format_args!(
                    "Heap before section build: {} (max block {})",
                    heap.free_bytes, heap.largest_block
                ),
            );
        }
    }

    #[inline(never)]
    fn book_initial_position(
        &self,
        access: &ResourceAccess<'_>,
        section: Handle,
        offset: Option<u32>,
        explicit: bool,
    ) {
        self.model(|state| {
            state.current.page = state
                .deferred
                .page
                .take()
                .map_or(state.next_page.max(0), i32::from)
        });
        if let Some(offset) = offset {
            if let Some(page) = unsafe { ReaderSection::page_for_offset(section, offset, false) } {
                self.model(|state| state.current.page = i32::from(page));
                self.book_clear_deferred();
            }
        }
        if explicit {
            self.book_clear_deferred();
        }
        self.model(|state| state.deferred.offset = None);
        if self.book_has_anchor(access) {
            if let Some(page) = self.book_anchor(access, false) {
                self.model(|state| state.current.page = i32::from(page));
                let anchor = self.anchor(access);
                self.book_log_formatted(
                    &[
                        b"Resolved anchor '",
                        unsafe { anchor.bytes() }.expect("retained anchor"),
                    ],
                    format_args!("' to page {}", page),
                );
            }
            self.clear_anchor(access);
        }
        if self.model(|state| state.deferred.percent) && self.book_page_count(access) > 0 {
            let count = self.book_page_count(access);
            self.model(|state| {
                let mut page = (state.deferred.spine_progress * count as f32) as i32;
                if page >= count {
                    page = count - 1;
                }
                state.current.page = page;
                state.deferred.percent = false;
            });
        }
        self.model(|state| {
            if state
                .facts
                .section
                .is_some_and(|facts| !facts.partial || facts.building)
            {
                state.partial_start_failed = false;
            }
        });
    }

    // Initial build locals end before drawing or decoding the first page.
    #[inline(never)]
    fn book_initial_section(
        &self,
        access: &ResourceAccess<'_>,
        spec: &abi::XpEpubRenderSpec,
    ) -> bool {
        // The borrowed href is consumed by its log before construction; no second
        // unbounded path allocation is kept through the build.
        self.book_loading_log(access);
        let (section, cached, recovering) = match self.book_open_section(access, spec) {
            Ok(opened) => opened,
            Err(reason) => {
                self.book_unopened(access, reason);
                return false;
            }
        };
        let spine = self.model(|state| state.current.spine);
        let complete = cached && !self.book_partial(access);
        let explicit_offset = self.model(|state| state.deferred.offset);
        let offset = if explicit_offset.is_some() {
            explicit_offset
        } else if self.model(|state| state.deferred.page.is_some())
            || self.book_has_anchor(access)
            || self.model(|state| state.current.spine != state.cached.spine)
        {
            None
        } else {
            self.model(|state| state.cached.offset)
        };
        if !complete {
            if self.book_partial(access) {
                if unsafe { self.leaves.log_on(0) } != 0 {
                    self.book_log_formatted(
                        &[],
                        format_args!(
                            "Partial cache found ({} pages), resuming build...",
                            self.book_page_count(access)
                        ),
                    );
                }
            } else {
                self.book_log(0, b"Cache not found, building...");
            }
            if self.model(|state| state.deferred.percent) {
                if !self.reserve_indexing(access) {
                    return false;
                }
                self.indexing_popup(access);
                self.set_render_refresh_counter(access, 1);
                if !self.book_room(access) {
                    self.drop_section(access);
                    self.book_error(access, true);
                    return false;
                }
                let loan = self.book_loan(access);
                let created = unsafe {
                    ReaderSection::create(
                        section,
                        spec,
                        Some(indexing_popup).map(|call| super::section_owner::Popup {
                            call,
                            context: (self as *const Self).cast_mut().cast(),
                        }),
                        self.runtime,
                    )
                };
                self.publish_section(access);
                if !created {
                    self.book_log(1, b"Failed to persist page data to SD");
                    self.chapter_failed(access, Some(loan));
                    return false;
                }
                loan.end();
            } else {
                let target = self.model(|state| {
                    state
                        .deferred
                        .page
                        .map_or(state.next_page.max(0), i32::from)
                });
                let anchor = self.book_has_anchor(access);
                let covered = self.book_partial(access)
                    && if anchor {
                        self.book_anchor(access, true).is_some()
                    } else {
                        (recovering && target < self.book_page_count(access))
                            || target.wrapping_add(PARTIAL_REBUILD_START_MARGIN)
                                < self.book_page_count(access)
                    };
                if covered {
                    if unsafe { self.leaves.log_on(0) } != 0 {
                        self.book_log_formatted(
                            &[],
                            format_args!(
                                "Partial covers target {} of {}; deferring extension build",
                                target,
                                self.book_page_count(access)
                            ),
                        );
                    }
                } else {
                    let popup = self.book_build_popup(access, section, spine, anchor, target);
                    if popup {
                        if !self.reserve_indexing(access) {
                            return false;
                        }
                        self.indexing_popup(access);
                        self.set_render_refresh_counter(access, 1);
                    }
                    self.model(|state| state.build_popup = !popup);
                    #[cfg(feature = "app-test")]
                    let has_ttf = self.overlay_geometry().has_ttf != 0;
                    #[cfg(all(not(feature = "app-test"), feature = "vector-fonts"))]
                    let has_ttf = unsafe {
                        crate::font_vector::loaded(self.resources.font_owner.get().cast())
                    };
                    #[cfg(not(any(feature = "app-test", feature = "vector-fonts")))]
                    let has_ttf = false;
                    if has_ttf {
                        unsafe { self.leaves.font_release(self.resources.font_owner) };
                    }
                    if !self.book_room(access) {
                        self.drop_section(access);
                        self.model(|state| state.build_popup = false);
                        self.book_error(access, true);
                        return false;
                    }
                    self.book_log_heap();
                    let started_at = unsafe { (self.runtime.now_ms)() };
                    let started = {
                        let _loan = self.book_loan(access);
                        let started = unsafe {
                            ReaderSection::launch(
                                section,
                                spec,
                                Some(build_popup).map(|call| super::section_owner::Popup {
                                    call,
                                    context: (self as *const Self).cast_mut().cast(),
                                }),
                                self.runtime,
                            )
                        };
                        self.publish_section(access);
                        started
                    };
                    if !started {
                        self.book_log(1, b"Failed to start section build");
                        self.model(|state| state.build_popup = false);
                        self.chapter_failed(access, None);
                        return false;
                    }
                    #[cfg(all(
                        feature = "display-uc8253",
                        not(feature = "reader-strips"),
                        not(feature = "app-test")
                    ))]
                    if !cached
                        && target == 0
                        && !anchor
                        && offset.unwrap_or(0) == 0
                        && self.preserve_page_on_shortage()
                    {
                        unsafe {
                            crate::font_sd::begin_first_page_records(
                                self.resources.font_owner.get().cast(),
                                spec.font,
                            )
                        };
                    }
                    while !self.book_complete(access)
                        && if anchor {
                            self.book_anchor(access, false).is_none()
                        } else if let Some(offset) = offset {
                            unsafe { !ReaderSection::reached_offset(section, offset) }
                        } else {
                            self.book_page_count(access) <= target
                        }
                    {
                        if self.model(|state| state.build_popup)
                            && unsafe { (self.runtime.now_ms)() }.wrapping_sub(started_at)
                                >= BUILD_POPUP_DEADLINE_MS
                        {
                            self.show_build_popup(access);
                        }
                        #[cfg(feature = "display-uc8279c-a4")]
                        {
                            use super::render_resources::physical::{Kind, Op, Physical};
                            self.leaves.operation(&Op::new(Kind::IdleA4));
                        }
                        if !self.book_build_more(access) {
                            self.book_log(1, b"Failed during incremental section build");
                            self.model(|state| state.build_popup = false);
                            self.chapter_failed(access, None);
                            return false;
                        }
                    }
                    self.model(|state| state.build_popup = false);
                }
            }
        } else {
            self.book_log(0, b"Cache found, skipping build...");
        }
        self.book_initial_position(access, section, offset, explicit_offset.is_some());
        true
    }

    // Preparation ends before nested page drawing starts.
    #[inline(never)]
    fn book_viewport(&self, out: &mut MaybeUninit<Viewport>) {
        let mut margins = [0; 4];
        self.leaves.read_margins(&mut margins);
        let margin = i32::from(self.settings(false).screen_margin);
        let geometry = self.overlay_geometry();
        for index in [0, 1, 3] {
            margins[index] = margins[index].wrapping_add(margin);
        }
        let status = geometry.status_height;
        margins[2] += margin + status;
        if self.model(|state| state.auto_turn)
            && (status == 0 || status == geometry.progress_height)
        {
            margins[2] += geometry.status_margin;
        }
        let width = geometry
            .width
            .wrapping_sub(margins[3])
            .wrapping_sub(margins[1]) as u16;
        let height = geometry
            .height
            .wrapping_sub(margins[0])
            .wrapping_sub(margins[2]) as u16;
        self.model(|state| state.viewport = (width, height));
        unsafe {
            let ptr = out.as_mut_ptr();
            core::ptr::addr_of_mut!((*ptr).margins).write(margins);
            self.leaves.settings_render_spec(
                self.resources.font_owner,
                width,
                height,
                core::ptr::addr_of_mut!((*ptr).spec),
            );
        }
    }

    pub(super) fn indexing_popup(&self, _access: &ResourceAccess<'_>) {
        #[cfg(all(
            feature = "display-uc8253",
            not(feature = "reader-strips"),
            not(feature = "app-test")
        ))]
        if self.preserve_page_on_shortage() {
            self.remember_before_popup(_access);
        }
        self.book_popup(ids::STR_INDEXING);
    }

    #[cfg(all(
        feature = "display-uc8253",
        not(feature = "reader-strips"),
        not(feature = "app-test")
    ))]
    pub(super) fn remember_before_popup(&self, access: &ResourceAccess<'_>) {
        let labels = self.page_resources(access).receipt().map(|receipt| {
            super::render_resources::ActionLabels {
                messages: receipt.messages,
                progress: receipt.progress,
            }
        });
        self.with_recovery(|_, saved| {
            if saved.before_indexing.is_none() {
                saved.before_indexing = labels;
            }
        });
    }

    fn book_popup(&self, label: u16) {
        unsafe { self.resources.popup_draw(self.resources.translate(label)) };
    }

    fn book_clear(&self, access: &ResourceAccess<'_>) {
        self.render_operation(access, RenderCommand::Clear(255));
    }

    fn book_display(&self, access: &ResourceAccess<'_>) {
        self.render_operation(access, RenderCommand::Display(Refresh::Fast));
    }

    fn book_error(&self, access: &ResourceAccess<'_>, radio: bool) {
        if !radio && self.section(access).is_none() {
            self.model(|state| state.partial_start_failed = true);
            let (spine, page, count) = self.model(|state| state.last_saved);
            if spine >= 0 && page >= 0 && page < count {
                // Only an explicit subsequent input retries this saved, readable position.
                self.clear_anchor(access);
                self.model(|state| {
                    state.deferred = Default::default();
                    state.current.spine = spine;
                    state.current.page = page;
                    state.next_page = page;
                    state.cached.spine = spine;
                    state.cached.pages = count;
                    state.cached.offset = None;
                    state.partial_start_failed = true;
                });
            }
        }
        self.book_clear(access);
        let label = if radio {
            ids::STR_BT_BUILD_REFUSED
        } else {
            ids::STR_INDEX_FAILED
        };
        self.draw_chapter_error(label);
        self.model(|state| state.auto_turn = false);
    }

    fn draw_chapter_error(&self, label: u16) {
        // A direct footer has no pixels between strips. Record it in the same
        // white frame as the message, before the single FAST refresh.
        #[cfg(all(feature = "band-only", target_os = "none", not(feature = "app-test")))]
        if let Some(app) = crate::app::app() {
            use super::option_popup::white;
            let geometry = self.overlay_geometry();
            let clip = Rect {
                x: 0,
                y: 0,
                w: geometry.width as i16,
                h: geometry.height as i16,
            };
            let error = white::Notice::ChapterError { label, clip };
            let _ = unsafe { white::notice(app, error) };
            return;
        }
        let empty = app_abi::TerminatedText::from_cstr(c"");
        let r = self.resources;
        let back = ids::STR_BACK;
        unsafe { r.draw_footer(&[r.translate_terminated(back), empty, empty, empty]) };
        self.book_popup(label);
    }

    #[inline(never)]
    fn book_error_text(&self, label: u16) {
        let geometry = self.overlay_geometry();
        let text = unsafe { self.resources.translate(label) };
        let width = unsafe { self.resources.text_width(text, geometry.ui_font_12, 1) };
        let command = Command {
            rect: Rect {
                x: ((geometry.width - width) / 2) as i16,
                y: 300,
                w: 0,
                h: 0,
            },
            font: geometry.ui_font_12,
            kind: xp_ui::scene::Kind::Text as u8,
            paint: 0,
            style: 1,
            ..Command::default()
        };
        let clip = Rect {
            x: 0,
            y: 0,
            w: geometry.width as i16,
            h: geometry.height as i16,
        };
        // Retain the existing injected fixture boundary; shipping paints directly.
        #[cfg(any(test, feature = "app-test"))]
        unsafe {
            (self.resources.text_draw)(&command, clip, text)
        };
        #[cfg(not(any(test, feature = "app-test")))]
        unsafe {
            crate::text_run::reader_error(&command, clip, text.bytes().unwrap_or_default())
        };
    }

    fn book_sync_error(&self) {
        if self.model(|state| core::mem::take(&mut state.sync_save_error)) {
            self.book_popup(ids::STR_SAVE_PROGRESS_FAILED);
        }
    }

    fn book_room(&self, access: &ResourceAccess<'_>) -> bool {
        #[cfg(feature = "app-test")]
        if let Some(hook) = self.book_render_hooks {
            return unsafe { (hook.room)(hook.context) != 0 };
        }
        self.make_build_room(access)
    }

    fn book_status(&self, access: &ResourceAccess<'_>) {
        #[cfg(feature = "app-test")]
        if let Some(hook) = self.book_render_hooks {
            unsafe { (hook.status)(hook.context) };
            return;
        }
        self.render_status_bar(access);
    }

    fn book_clear_deferred(&self) {
        self.clear_deferred();
        #[cfg(feature = "app-test")]
        if let Some(hook) = self.book_render_hooks {
            unsafe { (hook.clear)(hook.context) };
        }
    }

    fn book_apply_deferred(&self, access: &ResourceAccess<'_>) {
        #[cfg(feature = "app-test")]
        if let Some(hook) = self.book_render_hooks {
            unsafe { (hook.deferred)(hook.context) };
            return;
        }
        self.apply_deferred(access);
    }

    fn book_bookmark(&self, access: &ResourceAccess<'_>) {
        #[cfg(feature = "app-test")]
        if let Some(hook) = self.book_render_hooks {
            unsafe { (hook.bookmark)(hook.context) };
            return;
        }
        self.update_bookmark_flag(access);
    }

    fn book_settle(&self, access: &ResourceAccess<'_>) {
        #[cfg(feature = "app-test")]
        if let Some(hook) = self.book_render_hooks {
            unsafe { (hook.settle)(hook.context) };
            return;
        }
        self.settle_overlay_refresh(access);
    }

    fn book_contents(&self, access: &ResourceAccess<'_>, page: Page, viewport: &Viewport) -> bool {
        #[cfg(feature = "app-test")]
        if let Some(hook) = self.book_render_hooks {
            unsafe {
                (hook.contents)(
                    hook.context,
                    page.borrow().fixture_pointer(),
                    viewport.margins.as_ptr(),
                )
            };
            drop(page);
            return true;
        }
        self.render_contents(
            access,
            page,
            viewport.spec.font,
            viewport.spec.dither_images(),
            viewport.margins,
            cfg!(feature = "reader-strips"),
        )
    }

    fn book_save(&self, access: &ResourceAccess<'_>, spine: i32, page: i32, count: i32) -> bool {
        #[cfg(feature = "app-test")]
        if let Some(hook) = self.book_render_hooks {
            return unsafe { (hook.save)(hook.context, spine, page, count) != 0 };
        }
        self.save_progress(access, spine, page, count)
    }

    fn book_uses_toolbar(&self) -> bool {
        #[cfg(feature = "app-test")]
        if let Some(hook) = self.book_render_hooks {
            return unsafe { (hook.toolbar)(hook.context) != 0 };
        }
        self.settings(false).menu_style == 1
    }

    fn book_overlay(&self, access: &ResourceAccess<'_>) {
        #[cfg(feature = "app-test")]
        if let Some(hook) = self.book_render_hooks {
            unsafe { (hook.overlay)(hook.context) };
            return;
        }
        self.render_overlay(access);
    }

    fn book_push(&self, access: &ResourceAccess<'_>) {
        #[cfg(feature = "app-test")]
        if let Some(hook) = self.book_render_hooks {
            unsafe { (hook.push)(hook.context) };
            return;
        }
        self.push_overlay_refresh(access);
    }

    fn book_page_count(&self, access: &ResourceAccess<'_>) -> i32 {
        unsafe { ReaderSection::page_count(self.section(access).expect("book section")).into() }
    }

    fn book_building(&self, access: &ResourceAccess<'_>) -> bool {
        unsafe { ReaderSection::building(self.section(access).expect("book section")) }
    }

    fn book_partial(&self, access: &ResourceAccess<'_>) -> bool {
        unsafe { ReaderSection::partial(self.section(access).expect("book section")) }
    }

    fn book_complete(&self, access: &ResourceAccess<'_>) -> bool {
        unsafe { ReaderSection::complete(self.section(access).expect("book section")) }
    }

    fn book_build_more(&self, access: &ResourceAccess<'_>) -> bool {
        let result = unsafe {
            ReaderSection::advance(
                self.section(access).expect("book section"),
                FOREGROUND_BUILD_PAGES,
                false,
            )
        };
        self.publish_section(access);
        result
    }

    fn book_anchor(&self, access: &ResourceAccess<'_>, cached: bool) -> Option<u16> {
        let anchor = self.anchor(access);
        unsafe { ReaderSection::find_anchor(self.section(access)?, anchor.bytes()?, cached) }
    }

    fn book_has_anchor(&self, access: &ResourceAccess<'_>) -> bool {
        !self.anchor_is_empty(access)
    }

    fn book_build_to_page(&self, access: &ResourceAccess<'_>) -> bool {
        while !self.book_complete(access)
            && self.model(|state| state.current.page) >= self.book_page_count(access)
        {
            if !self.book_build_more(access) {
                self.book_log(1, b"Failed during incremental section build");
                self.chapter_failed(access, None);
                return false;
            }
        }
        true
    }

    fn book_extend(&self, access: &ResourceAccess<'_>, spec: &abi::XpEpubRenderSpec) -> bool {
        let extending = self.model(|state| {
            state.facts.section.is_some_and(|facts| {
                (facts.partial || facts.building) && state.current.page >= i32::from(facts.pages)
            })
        });
        if (self.book_partial(access) || self.book_building(access))
            && self.model(|state| state.current.page) >= self.book_page_count(access)
            && !self.book_room(access)
        {
            self.drop_section(access);
            self.book_error(access, true);
            return false;
        }
        if self.book_partial(access)
            && self.model(|state| state.current.page) >= self.book_page_count(access)
        {
            if !self.reserve_indexing(access) {
                return false;
            }
            self.indexing_popup(access);
            self.set_render_refresh_counter(access, 1);
        }
        while self.book_partial(access)
            && self.model(|state| state.current.page) >= self.book_page_count(access)
        {
            if !self.book_building(access) {
                let started = unsafe {
                    ReaderSection::launch(self.section(access).unwrap(), spec, None, self.runtime)
                };
                self.publish_section(access);
                if !started {
                    self.book_log(1, b"Failed to start partial extension build");
                    self.chapter_failed(access, None);
                    return false;
                }
            }
            if !self.book_build_to_page(access) {
                return false;
            }
        }
        let succeeded = !self.book_building(access) || self.book_build_to_page(access);
        if succeeded && extending {
            self.model(|state| state.partial_start_failed = false);
        }
        succeeded
    }

    pub(super) fn preserve_page_on_shortage(&self) -> bool {
        #[cfg(all(
            feature = "display-uc8253",
            not(feature = "reader-strips"),
            not(feature = "app-test")
        ))]
        {
            self.recovery.is_some()
        }
        #[cfg(not(all(
            feature = "display-uc8253",
            not(feature = "reader-strips"),
            not(feature = "app-test")
        )))]
        {
            false
        }
    }

    fn load_render_page(
        &self,
        access: &ResourceAccess<'_>,
        section: Handle,
        index: i32,
    ) -> Result<Page, (super::page_owner::LoadError, Option<Page>)> {
        use super::page_owner::LoadError;
        #[cfg(all(
            feature = "display-uc8253",
            not(feature = "reader-strips"),
            not(feature = "app-test")
        ))]
        if self.preserve_page_on_shortage() {
            let load = || unsafe {
                let page =
                    ReaderSection::load_page_result(section, index).map_err(|err| (err, None))?;
                if let Err(err) = self.try_assign_page_metadata(access, &page) {
                    return Err((err, Some(page)));
                }
                Ok(page)
            };
            return match load() {
                Err((LoadError::Memory, rejected)) => {
                    drop(rejected);
                    unsafe { self.leaves.font_release(self.resources.font_owner) };
                    load()
                }
                result => result,
            };
        }
        let page = unsafe { self.load_page(section, index) }.ok_or_else(|| {
            self.book_log(1, b"Failed to load page from SD - clearing section cache");
            (LoadError::Source, None)
        })?;
        if !self.assign_page_metadata(access, &page) {
            self.book_log(1, b"Failed to copy page metadata - clearing section cache");
            return Err((LoadError::Source, Some(page)));
        }
        Ok(page)
    }

    // Loading and its failures leave no locals under the paint of the page.
    #[inline(never)]
    fn book_open_page(&self, access: &ResourceAccess<'_>, viewport: &Viewport) -> Option<Page> {
        let section = self.section(access).expect("book section");
        let index = self.model(|state| state.current.page);
        let page = self.load_render_page(access, section, index);
        let Ok(page) = page else {
            #[cfg(all(feature = "display-uc8253", not(feature = "reader-strips")))]
            if matches!(page, Err((super::page_owner::LoadError::Memory, _))) {
                #[cfg(not(feature = "app-test"))]
                self.hold_page(access);
                #[cfg(feature = "app-test")]
                self.model(|state| {
                    state.retry_render = true;
                    state.auto_turn = false;
                    state.manual_turn = 0;
                    state.manual_touch = false;
                });
                return None;
            }
            if self.preserve_page_on_shortage() {
                self.book_log(1, b"Failed to load page from SD - clearing section cache");
            }
            let give_up = self.model(|state| {
                state.auto_turn = false;
                state.page_retries = state.page_retries.wrapping_add(1);
                state.page_retries > 3
            });
            unsafe {
                ReaderSection::abandon(section);
                ReaderSection::clear(section);
            }
            self.drop_section(access);
            if give_up {
                self.book_log(1, b"Page load retry limit reached, aborting");
                self.model(|state| state.page_retries = 0);
                self.book_clear(access);
                self.book_error_text(ids::STR_PAGE_LOAD_ERROR);
                self.book_display(access);
            } else {
                self.request_update();
            }
            self.book_sync_error();
            return None;
        };
        if self.preserve_page_on_shortage() {
            self.book_clear(access);
        }
        let info = page.borrow().info(self.leaves);
        self.model(|state| {
            state.page_retries = 0;
            state.visible_offset = Some(info.visible_offset);
            state.link_margins = (viewport.margins[3], viewport.margins[0]);
        });
        Some(page)
    }

    #[inline(always)]
    fn book_render_page(&self, access: &ResourceAccess<'_>, viewport: &Viewport) -> bool {
        let index = self.model(|state| state.current.page);
        let Some(page) = self.book_open_page(access, viewport) else {
            return false;
        };
        let start = unsafe { (self.runtime.now_ms)() };
        if !self.book_contents(access, page, viewport) {
            #[cfg(all(
                feature = "display-uc8253",
                not(feature = "reader-strips"),
                not(feature = "app-test")
            ))]
            if self.preserve_page_on_shortage() {
                self.hold_page(access);
                return false;
            }
            self.model(|state| {
                state.facts.frame_stale = true;
                #[cfg(all(feature = "display-uc8253", not(feature = "reader-strips")))]
                {
                    state.retry_render = true;
                    state.auto_turn = false;
                    state.manual_turn = 0;
                    state.manual_touch = false;
                }
            });
            return false;
        }
        self.book_page_rendered(access, start, index);
        true
    }

    #[inline(never)]
    fn book_page_rendered(&self, access: &ResourceAccess<'_>, start: u32, index: i32) {
        #[cfg(not(all(
            feature = "display-uc8253",
            not(feature = "reader-strips"),
            not(feature = "app-test")
        )))]
        let _ = index;
        if unsafe { self.leaves.log_on(0) } != 0 {
            let elapsed = unsafe { (self.runtime.now_ms)() }.wrapping_sub(start) as i32;
            self.book_log_formatted(&[], format_args!("Rendered page in {}ms", elapsed));
        }
        let now = unsafe { (self.runtime.now_ms)() };
        self.model(|state| {
            state.last_render_ms = now;
            #[cfg(all(feature = "display-uc8253", not(feature = "reader-strips")))]
            {
                state.retry_render = false;
            }
        });
        #[cfg(all(
            feature = "display-uc8253",
            not(feature = "reader-strips"),
            not(feature = "app-test")
        ))]
        if self.preserve_page_on_shortage() {
            let section = self.section(access).expect("book section");
            let range = usize::try_from(index)
                .ok()
                .and_then(|index| unsafe { ReaderSection::building_page_range(section, index) });
            let clips = self.has_clippings().then(|| {
                let pages = self.model(|s| s.facts.section.map_or(0, |section| section.pages));
                (pages, self.clipping_layout_signature())
            });
            self.with_recovery(|s, saved| {
                saved.committed_position = Some(s.current);
                saved.committed_range = range;
                saved.committed_clips = clips;
                saved.before_indexing = None;
                saved.retry_position = None;
            });
        }
        self.mark_page_rendered(access);
        #[cfg(feature = "app-test")]
        if let Some(hook) = self.book_render_hooks {
            unsafe { (hook.mark)(hook.context) };
        }
    }

    fn book_notices(&self) {
        self.book_sync_error();
        if self.model(|state| core::mem::take(&mut state.screenshot)) {
            super::super::take_screenshot(self.runtime);
        }
        if self.model(|state| state.bookmark_notice.is_some()) {
            self.book_popup(if self.model(|state| state.bookmark_removed) {
                ids::STR_BOOKMARK_REMOVED
            } else {
                ids::STR_BOOKMARK_ADDED
            });
        }
        if self.model(|state| state.dictionary_notice.is_some()) {
            self.book_popup(ids::STR_DICT_NO_DICT_SET);
        }
        #[cfg(feature = "app-test")]
        let corrupt = unsafe { (self.leaves.fonts_take_corrupt_notice)() } != 0;
        #[cfg(not(feature = "app-test"))]
        let corrupt = unsafe { crate::font_sd::xp_sd_font_take_corrupt_notice() } != 0;
        if corrupt {
            let since = unsafe { (self.runtime.now_ms)() };
            self.model(|state| {
                state.font_notice = Some(TimedNotice {
                    message: Notice::FontDamaged,
                    since,
                })
            });
        }
        if self.model(|state| state.font_notice.is_some()) {
            self.book_popup(ids::STR_FONT_DAMAGED);
        }
        if let Some(message) =
            self.model(|state| state.clipping_notice.map(|notice| notice.message))
        {
            self.book_popup(match message {
                Notice::ClipSaved => ids::STR_CLIPPING_SAVED,
                Notice::ClipRemoved => ids::STR_CLIPPING_REMOVED,
                Notice::ClipLimit => ids::STR_CLIPPING_LIMIT_REACHED,
                Notice::ClipFailed => ids::STR_CLIPPING_FAILED,
                Notice::ClipDeleteFailed => ids::STR_CLIPPING_DELETE_FAILED,
                Notice::ClipExportFailed => ids::STR_CLIPPING_EXPORT_FAILED,
                _ => unreachable!("clipping notice"),
            });
        }
    }

    // An empty chapter or a page past its end. The caller draws nothing more.
    #[inline(never)]
    fn book_refuse_page(&self, access: &ResourceAccess<'_>, preserve: bool) {
        if self.book_page_count(access) == 0 {
            if preserve {
                self.book_clear(access);
            }
            self.book_log(0, b"No pages to render");
            self.book_error_text(ids::STR_EMPTY_CHAPTER);
            self.book_status(access);
            self.book_display(access);
            self.model(|state| {
                state.facts.frame_stale = false;
                state.auto_turn = false;
            });
            self.book_sync_error();
            return;
        }
        let page = self.model(|state| state.current.page);
        if preserve {
            self.book_clear(access);
        }
        if unsafe { self.leaves.log_on(0) } != 0 {
            self.book_log_formatted(
                &[],
                format_args!(
                    "Page out of bounds: {} (max {})",
                    page,
                    self.book_page_count(access)
                ),
            );
        }
        self.book_error_text(ids::STR_OUT_OF_BOUNDS);
        self.book_status(access);
        self.book_display(access);
        self.model(|state| state.auto_turn = false);
        self.book_sync_error();
    }

    #[inline(never)]
    fn book_save_position(&self, access: &ResourceAccess<'_>) {
        let (spine, page, saved) =
            self.model(|state| (state.current.spine, state.current.page, state.last_saved));
        if spine != saved.0 || page != saved.1 || self.book_page_count(access) != saved.2 {
            let section = self.section(access).unwrap();
            let estimated = unsafe { ReaderSection::estimated_pages(section) };
            if self.book_save(access, spine, page, estimated) {
                let page = self.model(|state| state.current.page);
                let estimated = unsafe { ReaderSection::estimated_pages(section) };
                self.model(|state| state.last_saved = (state.current.spine, page, estimated));
            }
        }
    }

    pub(super) fn render_book(&self, access: &ResourceAccess<'_>) {
        if !self.preserve_page_on_shortage() {
            self.clear_page_metadata(access);
        }
        let Some(book) = self.book(access) else {
            return;
        };
        unsafe { self.leaves.radio_settle_start() };
        self.book_settle(access);
        self.discard_overlay_page(access);
        #[cfg(feature = "app-test")]
        if let Some(hook) = self.book_render_hooks {
            unsafe { (hook.discard)(hook.context) };
        }
        self.model(|state| state.current.spine = state.current.spine.max(0));
        let count = unsafe { (super::session_book::spine_count)(book.as_ptr()) };
        self.model(|state| state.current.spine = state.current.spine.min(count));
        if self.model(|state| state.current.spine) == count {
            return;
        }
        let mut viewport = MaybeUninit::uninit();
        self.book_viewport(&mut viewport);
        let viewport = unsafe { viewport.assume_init_ref() };
        if self.section(access).is_none() && !self.book_initial_section(access, &viewport.spec) {
            return;
        }
        if !self.book_extend(access, &viewport.spec) {
            return;
        }
        if !self.book_building(access)
            && self.book_page_count(access) > 0
            && self.model(|state| state.current.page) >= self.book_page_count(access)
        {
            let page = self.book_page_count(access) - 1;
            self.model(|state| state.current.page = page);
        }
        self.book_apply_deferred(access);
        let preserve = self.preserve_page_on_shortage();
        if !preserve {
            self.book_clear(access);
        }
        let page = self.model(|state| state.current.page);
        let count = self.book_page_count(access);
        if count == 0 || page < 0 || page as u32 >= count as u32 {
            self.book_refuse_page(access, preserve);
            return;
        }
        self.book_bookmark(access);
        if !self.book_render_page(access, viewport) {
            return;
        }
        self.book_save_position(access);
        self.book_notices();
        self.model(|state| state.facts.frame_stale = false);
        if self.model(|state| !matches!(state.overlay, Overlay::Page)) && self.book_uses_toolbar() {
            #[cfg(all(
                feature = "display-uc8253",
                not(feature = "reader-strips"),
                target_os = "none",
                not(feature = "app-test")
            ))]
            if unsafe { self.toolbar_from_page(access, true) } {
                return;
            }
            let stored = self.render_operation(access, RenderCommand::StoreBw) != 0;
            self.model(|state| state.page_stored = stored);
            self.book_overlay(access);
            if let Some(popup) = self.overlay_popup(access) {
                if unsafe { (self.leaves.popup_active)(popup.as_ptr()) } != 0 {
                    self.paint_popup_content(popup);
                }
            }
            self.book_push(access);
        }
    }
}
