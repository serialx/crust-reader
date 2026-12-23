use super::session_section::Section as ReaderSection;
use super::{
    abi, app_abi,
    page::Page,
    selection_metadata::SelectionMetadata,
    state::{ChildIntent, Notice, TimedNotice},
    EpubSession, ResourceAccess, Text,
};

#[cfg(feature = "app-test")]
use super::page::{Factory, Pending};

pub(super) const SELECTION_CLIP: u8 = 0;
const SELECTION_LOOKUP: u8 = 1;
pub(super) const SELECTION_DEFINITION: u8 = 2;
pub(super) const PAGE_WINDOW: usize = 3;

pub(super) struct SelectionPages(pub(super) [Option<Page>; PAGE_WINDOW]);

impl Drop for SelectionPages {
    fn drop(&mut self) {
        for page in self.0.iter_mut().rev() {
            drop(page.take());
        }
    }
}

#[derive(Clone, Copy)]
pub(super) struct SelectionCapture {
    pub(super) spine: u16,
    pub(super) page: i32,
    pub(super) count: u16,
    pub(super) signature: u32,
}

impl EpubSession {
    fn clipping_notice(&self, message: Notice) {
        let since = unsafe { (self.runtime.now_ms)() };
        self.model(|state| state.clipping_notice = Some(TimedNotice { message, since }));
        self.request_update();
    }

    pub(super) fn open_dictionary_word_select(&self) {
        self.select_dictionary_word(None);
    }

    fn select_dictionary_word(&self, restore: Option<[u16; 2]>) {
        #[cfg(feature = "app-test")]
        if let Some(hooks) = self.menu_hooks {
            unsafe { (hooks.dictionary)(hooks.context) };
            return;
        }
        if self.settings(false).dictionary_available == 0 {
            let since = unsafe { (self.runtime.now_ms)() };
            self.model(|state| {
                state.dictionary_notice = Some(TimedNotice {
                    message: Notice::Dictionary,
                    since,
                })
            });
            self.request_update();
        } else {
            self.select_range(-1, -1, SELECTION_LOOKUP, restore);
        }
    }

    pub(super) fn start_clip_selection(&self, x: i32, y: i32, mode: u8) {
        self.select_range(x, y, mode, None);
    }

    #[inline(never)]
    fn selection_capture(&self) -> Option<SelectionCapture> {
        let access = self.lock_resources();
        if self.model(|state| state.scene_gate.failed) {
            drop(access);
            self.request_update();
            return None;
        }
        if self.section(&access).is_none() || self.book(&access).is_none() {
            return None;
        }
        let capture = self.model(|state| {
            let section = state.facts.section?;
            (state.current.page >= 0 && state.current.page < i32::from(section.pages)).then_some(
                SelectionCapture {
                    spine: state.current.spine as u16,
                    page: state.current.page,
                    count: section.pages,
                    signature: 0,
                },
            )
        })?;
        if cfg!(feature = "reader-strips") {
            self.release_idle_strips(&access);
        }
        Some(capture)
    }

    fn select_range(&self, x: i32, y: i32, mode: u8, restore: Option<[u16; 2]>) {
        #[cfg(feature = "app-test")]
        if let Some(hooks) = self.menu_hooks {
            unsafe { (hooks.selection)(hooks.context, x, y, mode) };
            return;
        }
        if mode > SELECTION_DEFINITION {
            return;
        }
        let Some(capture) = self.selection_capture() else {
            return;
        };
        let Some(book) = self.loop_book() else {
            return;
        };
        let mut pages = SelectionPages(core::array::from_fn(|_| None));
        let mut loaded = 0;
        while loaded < PAGE_WINDOW
            && capture.page.wrapping_add(loaded as i32) < i32::from(capture.count)
        {
            let page = {
                let access = self.lock_resources();
                if self.model(|state| {
                    state.scene_gate.failed || state.current.spine != i32::from(capture.spine)
                }) {
                    drop(access);
                    self.request_update();
                    return;
                }
                let Some(section) = self.section(&access) else {
                    drop(access);
                    self.request_update();
                    return;
                };
                let raw =
                    unsafe { self.load_page(section, capture.page.wrapping_add(loaded as i32)) };
                self.publish_section(&access);
                raw
            };
            let Some(page) = page else {
                break;
            };
            if loaded == 0 && x >= 0 && self.has_clippings() {
                let access = self.lock_resources();
                if self.model(|state| {
                    state.scene_gate.failed || state.current.spine != i32::from(capture.spine)
                }) || self.section(&access).is_none()
                {
                    drop(access);
                    self.request_update();
                    return;
                }
                let index = self.clipping_at_point(&access, page.borrow(), x, y);
                if index >= 0 {
                    drop(access);
                    let removed = self.remove_clipping(index as u32);
                    #[cfg(feature = "app-test")]
                    self.clipping_fixture.removed(index as u32, removed);
                    if !removed {
                        self.loop_log_formatted(
                            1,
                            b"CLIP",
                            format_args!("Failed to delete highlighted clipping {index}"),
                            &[],
                        );
                    }
                    self.clipping_notice(if removed {
                        Notice::ClipRemoved
                    } else {
                        Notice::ClipDeleteFailed
                    });
                    return;
                }
            }
            pages.0[loaded] = Some(page);
            loaded += 1;
        }
        if loaded == 0 {
            self.loop_log_formatted(
                1,
                b"CLIP",
                format_args!(
                    "Failed to load page {} for clipping selection",
                    capture.page
                ),
                &[],
            );
            self.request_update();
            return;
        }
        if self.model(|state| state.viewport.0 == 0 || state.viewport.1 == 0) {
            self.loop_log_at(
                1,
                b"CLIP",
                &[b"Cannot anchor clipping before the reader viewport is initialized"],
            );
            self.request_update();
            return;
        }
        let capture = SelectionCapture {
            signature: self.clipping_layout_signature(),
            ..capture
        };
        let mut margins = [0; 4];
        unsafe { (self.leaves.render_margins)(margins.as_mut_ptr()) };
        let Some(toc) = (unsafe {
            (super::session_book::toc_for_spine)(book.as_ptr(), i32::from(capture.spine))
        }) else {
            self.request_update();
            return;
        };
        let Some(metadata) = SelectionMetadata::capture(self, book, toc) else {
            self.request_update();
            return;
        };
        let margin = i32::from(self.settings(false).screen_margin);
        let args = abi::XpEpubSelectionArgs {
            left: margins[3] + margin,
            top: margins[0] + margin,
            x,
            y,
            mode,
            restore: u8::from(restore.is_some()),
            anchor: restore.unwrap_or_default()[0],
            cursor: restore.unwrap_or_default()[1],
        };
        #[cfg(feature = "app-test")]
        if matches!(pages.0[0], Some(Page::Legacy(_))) {
            let mut pending = Pending::new(core::array::from_fn(|index| pages.0[index].take()));
            if let Some(child) = pending.launch(Factory::Selection(&args)) {
                self.set_selection_metadata(metadata);
                self.push_child(child, ChildIntent::Selection(capture));
            } else {
                self.selection_failed();
            }
            return;
        }
        let child =
            super::children::clip::Clip::try_new(self.runtime, self.leaves, &mut pages, args);
        let Some(child) = child else {
            self.selection_failed();
            return;
        };
        self.set_selection_metadata(metadata);
        self.push_owned_child(
            Some(super::children::ReaderChild::Clip(child)),
            ChildIntent::Selection(capture),
        );
    }

    fn selection_failed(&self) {
        self.loop_log_at(
            1,
            b"CLIP",
            &[b"Failed to allocate clipping selection activity"],
        );
        self.request_update();
    }

    fn result_section(
        &self,
        access: &ResourceAccess<'_>,
    ) -> Option<super::session_section::Handle> {
        if self.model(|state| state.scene_gate.failed) {
            return None;
        }
        self.section(access)
    }

    #[inline(never)]
    pub(super) fn selection_result(
        &self,
        capture: SelectionCapture,
        result: Option<&app_abi::XpAppClipResult>,
    ) {
        // Move out before any callback; every return path releases the old capture.
        let metadata = self.take_selection_metadata();
        let Some(result) = result else {
            self.request_update();
            return;
        };
        let start = (capture.page as u16).wrapping_add(result.start_page_offset);
        let end = (capture.page as u16).wrapping_add(result.end_page_offset);
        {
            let access = self.lock_resources();
            if let Some(section) = self.result_section(&access) {
                if self.model(|state| state.current.spine == i32::from(capture.spine))
                    && end < unsafe { ReaderSection::page_count(section) }
                {
                    let offset = self.section_offset(&access, end);
                    self.model(|state| {
                        state.current.page = i32::from(end);
                        state.visible_offset = offset;
                    });
                }
            }
        }
        match result.action {
            2 => {
                self.add_bookmark();
                let since = unsafe { (self.runtime.now_ms)() };
                self.model(|state| {
                    state.bookmark_notice = Some(TimedNotice {
                        message: if state.bookmark_removed {
                            Notice::BookmarkRemoved
                        } else {
                            Notice::BookmarkAdded
                        },
                        since,
                    })
                });
                self.request_update();
            }
            1 => {
                // The reader resumes at the last selected page.
                let restore = (start == end).then_some(if result.cursor_at_start != 0 {
                    [result.end_word, result.start_word]
                } else {
                    [result.start_word, result.end_word]
                });
                drop(metadata);
                if self.open_dictionary_lookup(result.text.bytes, restore) {
                    #[cfg(target_os = "none")]
                    self.prepare_vocabulary(capture.spine, start, result.start_offset);
                }
            }
            _ => {
                let paragraph = {
                    let access = self.lock_resources();
                    self.result_section(&access)
                        .and_then(|_| self.section_paragraph(&access, start))
                        .unwrap_or(u16::MAX)
                };
                let record = crate::app::clippings::record::Record {
                    spine: capture.spine,
                    start_page: start,
                    end_page: end,
                    page_count: capture.count,
                    start_word: result.start_word,
                    end_word: result.end_word,
                    signature: capture.signature,
                    start_offset: result.start_offset,
                    end_offset: result.end_offset,
                    word_count: result.word_count,
                    paragraph,
                    ..Default::default()
                };
                let added = self.insert_clipping(record, metadata.chapter(), result.text) as u8;
                let exported = added == 0 && {
                    #[cfg(feature = "app-test")]
                    let legacy = self.loop_book().and_then(|book| unsafe {
                        super::test_support::legacy_progress::export(
                            book,
                            metadata.title(),
                            metadata.author(),
                            metadata.chapter(),
                            i32::from(start) + 1,
                            result.text,
                        )
                    });
                    let export = || {
                        self.export_clipping(
                            unsafe { metadata.title().bytes() }.unwrap_or_default(),
                            unsafe { metadata.author().bytes() }.unwrap_or_default(),
                            unsafe { metadata.chapter().bytes() }.unwrap_or_default(),
                            i32::from(start) + 1,
                            unsafe { result.text.bytes.bytes() }.unwrap_or_default(),
                        )
                    };
                    #[cfg(feature = "app-test")]
                    {
                        legacy.unwrap_or_else(export)
                    }
                    #[cfg(not(feature = "app-test"))]
                    {
                        export()
                    }
                };
                let message = if added == 1 {
                    Notice::ClipLimit
                } else if exported {
                    Notice::ClipSaved
                } else if added == 0 {
                    Notice::ClipExportFailed
                } else {
                    Notice::ClipFailed
                };
                self.clipping_notice(message);
            }
        }
    }

    fn open_dictionary_lookup(&self, initial: app_abi::Text, restore: Option<[u16; 2]>) -> bool {
        let page = {
            let access = self.lock_resources();
            let section = self.result_section(&access);
            let raw = section.and_then(|section| unsafe {
                self.load_page(section, self.model(|state| state.current.page))
            });
            if section.is_some() {
                self.publish_section(&access);
            }
            raw
        };
        let Some(page) = page else {
            self.loop_log_at(1, b"CLIP", &[b"Failed to load lookup page"]);
            self.request_update();
            return false;
        };
        let mut margins = [0; 4];
        unsafe { (self.leaves.render_margins)(margins.as_mut_ptr()) };
        let margin = i32::from(self.settings(false).screen_margin);
        let offsets = [margins[3] + margin, margins[0] + margin];
        #[cfg(feature = "app-test")]
        let page = match page {
            Page::Reader(page) => page,
            page @ Page::Legacy(_) => {
                let mut pending = Pending::new([Some(page), None, None]);
                let child = pending.launch(Factory::Dictionary {
                    left: margins[3] + margin,
                    top: margins[0] + margin,
                    initial,
                });
                let Some(child) = child else {
                    self.loop_log_at(1, b"CLIP", &[b"OOM: dictionary lookup activity"]);
                    self.request_update();
                    return false;
                };
                self.push_child(child, ChildIntent::Dictionary(restore));
                return true;
            }
        };
        if !self.launch_owned_lookup(page, offsets, initial, restore) {
            self.loop_log_at(1, b"CLIP", &[b"OOM: dictionary lookup activity"]);
            self.request_update();
            return false;
        }
        true
    }

    pub(super) fn dictionary_result(&self, cancelled: bool, restore: Option<[u16; 2]>) {
        #[cfg(target_os = "none")]
        drop(self.take_selection_metadata());
        if cancelled {
            return;
        }
        let mut input = core::mem::MaybeUninit::uninit();
        unsafe {
            self.leaves.input_facts(input.as_mut_ptr());
            if input.assume_init().touch == 0 {
                self.select_dictionary_word(restore);
            }
        }
    }
}

impl EpubSession {
    pub(super) fn open_footnotes(&self, reopen_menu: bool) {
        #[cfg(feature = "app-test")]
        if let Some(hooks) = self.menu_hooks {
            unsafe { (hooks.footnotes)(hooks.context, u8::from(reopen_menu)) };
            return;
        }
        enum Open {
            Href(Text),
            Page(Page),
        }
        let action = {
            let access = self.lock_resources();
            if self.model(|state| state.scene_gate.failed) {
                drop(access);
                self.request_update();
                return;
            }
            let Some(section) = self.section(&access) else {
                return;
            };
            if self.metadata_footnotes(&access) == 0 {
                return;
            }
            if self.metadata_footnotes(&access) == 1 {
                let Some(href) = self.metadata_footnote_href(&access, 0) else {
                    return;
                };
                Open::Href(href)
            } else {
                let page = self.model(|state| state.current.page);
                let raw = unsafe { self.load_page(section, page) };
                self.publish_section(&access);
                let Some(page) = raw else {
                    return;
                };
                Open::Page(page)
            }
        };
        match action {
            Open::Href(href) => self.navigate_href(href.bytes(), true),
            Open::Page(page) => {
                let mut margins = [0; 4];
                unsafe { (self.leaves.render_margins)(margins.as_mut_ptr()) };
                let margin = i32::from(self.settings(false).screen_margin);
                let offsets = [margins[3] + margin, margins[0] + margin];
                #[cfg(feature = "app-test")]
                let page = match page {
                    Page::Reader(page) => page,
                    page @ Page::Legacy(_) => {
                        let mut pending = Pending::new([Some(page), None, None]);
                        let child = pending.launch(Factory::Footnote {
                            left: margins[3] + margin,
                            top: margins[0] + margin,
                        });
                        let Some(child) = child else {
                            self.loop_log_at(
                                1,
                                b"ERA",
                                &[b"OOM: EpubReaderFootnoteSelectActivity"],
                            );
                            return;
                        };
                        self.push_child(child, ChildIntent::Footnote { reopen_menu });
                        return;
                    }
                };
                if !self.launch_owned_footnote(page, offsets, reopen_menu) {
                    self.loop_log_at(1, b"ERA", &[b"OOM: EpubReaderFootnoteSelectActivity"]);
                }
            }
        }
    }

    pub(super) fn footnote_result(&self, reopen_menu: bool, href: Option<&[u8]>) {
        if let Some(href) = href {
            self.navigate_href(href, true);
            self.request_update();
        } else if reopen_menu {
            self.open_reader_menu();
        } else {
            self.request_update();
        }
    }

    pub(super) fn open_clippings(&self) {
        #[cfg(feature = "app-test")]
        if let Some(hooks) = self.menu_hooks {
            unsafe { (hooks.clippings)(hooks.context) };
            return;
        }
        if self.clipping_count() == 0 {
            self.request_update();
            return;
        }
        #[cfg(feature = "app-test")]
        if let Some(factory) = self
            .legacy_children
            .get()
            .and_then(|legacy| legacy.child_clippings)
        {
            let Some(child) = core::ptr::NonNull::new(unsafe { factory() }) else {
                self.loop_log_at(1, b"CLIP", &[b"OOM: clipping list"]);
                return;
            };
            self.push_child(child, ChildIntent::Clippings);
            return;
        }
        self.launch_owned_clippings();
    }

    pub(super) fn clippings_result(&self, progress: Option<&app_abi::XpAppProgressResult>) {
        if let Some(progress) = progress {
            self.apply_progress(progress);
        } else {
            self.request_update();
        }
    }
}
