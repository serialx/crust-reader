use super::session_section::Section as ReaderSection;
use super::{abi, app_abi, state::Position, EpubSession, ResourceAccess, Text};
use core::ptr::NonNull;

impl EpubSession {
    pub(super) fn navigate_href(&self, href: &[u8], save: bool) {
        #[cfg(feature = "app-test")]
        if let Some(hooks) = self.child_hooks {
            unsafe {
                (hooks.navigate)(
                    hooks.context,
                    app_abi::Text::from_bytes(href),
                    u8::from(save),
                )
            };
            return;
        }
        let Some(book) = self.loop_book() else { return };
        let anchor = href
            .iter()
            .position(|byte| *byte == b'#')
            .map(|index| &href[index + 1..])
            .unwrap_or(&[]);
        // This replaces the native temporary anchor, which is moved into the
        // session only after successful resolution. There is one retained copy.
        let Ok(anchor) = Text::copy(anchor) else {
            return;
        };
        let target = if href.first() == Some(&b'#') {
            self.model(|state| state.current.spine)
        } else {
            unsafe {
                (super::session_book::resolve_href)(book.as_ptr(), app_abi::Text::from_bytes(href))
            }
        };
        if target < 0 {
            self.loop_log(format_args!("Could not resolve href: "), href);
            return;
        }
        if save {
            let (depth, spine, page) = self.model(|state| {
                let history = &mut state.history;
                if history.depth == 3 {
                    history.positions.copy_within(1..3, 0);
                    history.depth -= 1;
                }
                let page = if state.facts.section.is_some() {
                    state.current.page
                } else {
                    state.next_page
                };
                history.positions[usize::from(history.depth)] = Position {
                    spine: state.current.spine,
                    page,
                };
                history.depth += 1;
                (history.depth, state.current.spine, page)
            });
            self.loop_log(
                format_args!("Saved position [{depth}]: spine {spine}, page {page}"),
                &[],
            );
        }
        {
            let access = self.lock_resources();
            self.clear_deferred();
            self.set_anchor(&access, anchor);
            self.model(|state| {
                state.current.spine = target;
                state.next_page = 0;
            });
            self.drop_section(&access);
        }
        unsafe { (self.runtime.notify_render)() };
        self.loop_log(format_args!("Navigated to spine {target} for href: "), href);
    }

    pub(super) fn restore_position(&self) {
        #[cfg(feature = "app-test")]
        if let Some(hooks) = self.loop_hooks {
            unsafe { (hooks.restore)(hooks.context) };
            return;
        }
        let saved = self.model(|state| {
            if state.history.depth == 0 {
                return None;
            }
            state.history.depth -= 1;
            Some((
                state.history.depth,
                state.history.positions[usize::from(state.history.depth)],
            ))
        });
        let Some((depth, position)) = saved else {
            return;
        };
        self.loop_log(
            format_args!(
                "Restoring position [{depth}]: spine {}, page {}",
                position.spine, position.page
            ),
            &[],
        );
        {
            let access = self.lock_resources();
            self.clear_deferred();
            self.model(|state| {
                state.current.spine = position.spine;
                state.next_page = position.page;
            });
            self.drop_section(&access);
        }
        unsafe { (self.runtime.notify_render)() };
    }

    pub(super) fn clear_deferred(&self) {
        #[cfg(feature = "app-test")]
        if let Some(hooks) = self.overlay_input_hooks {
            unsafe {
                (hooks.clear)(hooks.context);
            }
            return;
        }
        #[cfg(feature = "app-test")]
        if let Some(hooks) = self.menu_hooks {
            unsafe { (hooks.clear)(hooks.context) };
            return;
        }
        #[cfg(feature = "app-test")]
        if let Some(hook) = self.projection_hooks {
            unsafe { (hook.clear)(hook.context) };
        }
        self.model(|state| {
            state.cached.pages = 0;
            state.cached.offset = None;
        });
    }

    pub(super) fn jump_to_percent(&self, percent: i32) {
        #[cfg(feature = "app-test")]
        if let Some(hooks) = self.menu_hooks {
            unsafe { (hooks.jump)(hooks.context, percent) };
            return;
        }
        let Some(book) = self.loop_book() else { return };
        let book = book.as_ptr();
        let size = unsafe { (super::session_book::size)(book) };
        if size == 0 {
            return;
        }
        let percent = percent.clamp(0, 100) as u32;
        let target = if percent == 100 {
            size - 1
        } else {
            (size / 100) * percent + (size % 100) * percent / 100
        };
        let count = unsafe { (super::session_book::spine_count)(book) };
        if count == 0 {
            return;
        }
        let found = unsafe { (super::session_book::spine_for_size)(book, target) };
        if found < 0 {
            return;
        }
        let spine = found;
        let Some(previous) = (if found > 0 {
            unsafe { (super::session_book::cumulative_size)(book, found - 1) }
        } else {
            Some(0)
        }) else {
            return;
        };
        let Some(end) = (unsafe { (super::session_book::cumulative_size)(book, spine) }) else {
            return;
        };
        let span = end.saturating_sub(previous);
        let progress = if span == 0 {
            0.0
        } else {
            target.wrapping_sub(previous) as f32 / span as f32
        };
        self.model(|state| state.deferred.spine_progress = progress.clamp(0.0, 1.0));
        {
            let access = self.lock_resources();
            self.clear_deferred();
            self.model(|state| {
                state.current.spine = spine;
                state.next_page = 0;
                state.deferred.percent = true;
            });
            self.drop_section(&access);
        }
        unsafe { (self.runtime.notify_render)() };
    }

    pub(super) fn apply_progress(&self, sync: &app_abi::XpAppProgressResult) {
        #[cfg(feature = "app-test")]
        if let Some(hooks) = self.menu_hooks {
            unsafe { (hooks.progress)(hooks.context, sync) };
            return;
        }
        #[cfg(feature = "app-test")]
        if let Some(hooks) = self.child_hooks {
            unsafe { (hooks.progress)(hooks.context, sync) };
            return;
        }
        let Some(book) = self.loop_book() else { return };
        let book = book.as_ptr();
        if sync.has_offset != 0
            && sync.spine >= 0
            && sync.spine < unsafe { (super::session_book::spine_count)(book) }
        {
            let access = self.lock_resources();
            self.clear_deferred();
            let page = self.section(&access).and_then(|section| {
                if self.model(|state| state.current.spine) != sync.spine {
                    return None;
                }
                unsafe { ReaderSection::page_for_offset(section, sync.offset, false) }
            });
            if let Some(page) = page {
                self.model(|state| state.current.page = i32::from(page));
            } else {
                self.model(|state| {
                    state.current.spine = sync.spine;
                    state.deferred.offset = Some(sync.offset);
                    state.next_page = sync.page.max(0);
                });
                self.drop_section(&access);
            }
            unsafe { (self.runtime.notify_render)() };
            return;
        }
        let mut target_spine = sync.spine;
        let mut target_page = sync.page;
        let active_total = self.estimated_pages().unwrap_or(0);
        let matches = self.model(|state| {
            state.facts.section.is_some()
                && sync.pages > 0
                && state.current.spine == sync.spine
                && sync.page >= 0
                && sync.page < sync.pages
                && active_total == sync.pages
        });
        if !matches && sync.has_saved_progress != 0 {
            let count = self
                .estimated_pages()
                .unwrap_or_else(|| self.model(|state| state.cached.pages));
            let spine = self.model(|state| state.current.spine);
            let saved = abi::XpEpubSavedProgress {
                xpath: sync.xpath,
                percentage: sync.percentage,
            };
            #[cfg(feature = "app-test")]
            let legacy = unsafe {
                super::test_support::legacy_progress::mapped(
                    NonNull::new(book).unwrap(),
                    &saved,
                    spine,
                    count,
                )
            };
            #[cfg(not(feature = "app-test"))]
            let legacy: Option<abi::XpEpubPosition> = None;
            if let Some(mapped) = legacy {
                target_spine = mapped.spine;
                target_page = mapped.page;
            } else {
                let access = self.lock_resources();
                if let Some(reader) = NonNull::new(book)
                    .and_then(|book| unsafe { super::session_book::reader_pointer(book) })
                {
                    let Some(position) =
                        (unsafe { self.mapped_progress(&access, reader, &saved, spine, count) })
                    else {
                        return;
                    };
                    target_spine = position.spine;
                    target_page = position.page;
                }
            }
        }
        let access = self.lock_resources();
        self.clear_deferred();
        if self.model(|state| state.current.spine) != target_spine {
            self.model(|state| {
                state.current.spine = target_spine;
                state.next_page = target_page;
            });
            self.drop_section(&access);
        } else if self.section(&access).is_some() {
            self.model(|state| {
                if state.current.page != target_page {
                    state.current.page = target_page.max(0);
                }
            });
        } else {
            self.model(|state| state.next_page = target_page);
        }
        unsafe { (self.runtime.notify_render)() };
    }

    pub(super) fn estimated_pages(&self) -> Option<i32> {
        let pages = self.model(|state| state.facts.section.map(|facts| facts.estimated_pages));
        #[cfg(feature = "app-test")]
        if let (Some(pages), Some(observer)) = (pages, self.estimate_observer) {
            unsafe { (observer.read)(observer.context, pages) };
        }
        pages
    }

    pub(super) fn apply_deferred(&self, access: &ResourceAccess<'_>) -> bool {
        #[cfg(feature = "app-test")]
        if let Some(intercept) = self.deferred_override {
            return unsafe { (intercept.apply)(intercept.context) } != 0;
        }
        let cached = self.model(|state| state.cached);
        if cached.offset.is_none() && cached.pages == 0 {
            return false;
        }
        let Some(section) = self.section(access) else {
            return false;
        };
        if unsafe { ReaderSection::building(section) } {
            return false;
        }
        let mut changed = false;
        if self.model(|state| state.current.spine) == cached.spine {
            let active_page = self.model(|state| state.current.page);
            let mut page = active_page;
            let mut mapped = false;
            if let Some(offset) = cached.offset {
                if let Some(result) =
                    unsafe { ReaderSection::page_for_offset(section, offset, false) }
                {
                    mapped = true;
                    page = i32::from(result);
                }
            }
            let count = i32::from(unsafe { ReaderSection::page_count(section) });
            if !mapped && cached.pages > 0 && count != cached.pages {
                let progress = active_page as f32 / cached.pages as f32;
                page = (progress * count as f32) as i32;
            }
            page = page.max(0);
            if count > 0 && page >= count {
                page = count - 1;
            }
            if page != active_page {
                self.model(|state| state.current.page = page);
                changed = true;
            }
        }
        self.clear_deferred();
        changed
    }

    pub(super) fn save_progress(
        &self,
        access: &ResourceAccess<'_>,
        spine: i32,
        page: i32,
        count: i32,
    ) -> bool {
        #[cfg(feature = "app-test")]
        if let Some(hooks) = self.menu_hooks {
            return unsafe { (hooks.save)(hooks.context, spine, page, count) != 0 };
        }
        #[cfg(feature = "app-test")]
        if let Some(hooks) = self.child_hooks {
            return unsafe { (hooks.save_progress)(hooks.context, spine, page, count) != 0 };
        }
        let Some(_) = self.book(access) else {
            return false;
        };
        // A fallback page is not evidence that the saved position was page zero.
        if page == 0 && spine >= 0 && self.model(|state| state.fallback_spine == spine) {
            let Some(path) = self.cache_path(access, b"/progress.bin") else {
                return false;
            };
            if self.resources.exists(&path) {
                self.loop_log_formatted(
                    1,
                    b"ERS",
                    format_args!("Saved position could not be read; keeping it"),
                    &[],
                );
                return true;
            }
        }
        let mut offset = None;
        if let Some(section) = self.section(access) {
            if spine == self.model(|state| state.current.spine)
                && page >= 0
                && page < i32::from(unsafe { ReaderSection::page_count(section) })
            {
                offset = self.model(|state| {
                    (page == state.current.page)
                        .then_some(state.visible_offset)
                        .flatten()
                });
                if offset.is_none() {
                    offset = unsafe { ReaderSection::offset_for_page(section, page as u16) };
                }
            }
        }
        #[cfg(feature = "app-test")]
        if let Some(result) = unsafe {
            super::test_support::legacy_progress::save_file(
                self.book(access).unwrap(),
                spine,
                page,
                count,
                offset,
            )
        } {
            return result;
        }
        let mut data = [0; 10];
        let size = xp_ui::reader::progress_encode(spine, page, count, offset, &mut data);
        if size == 0 {
            self.loop_log_formatted(
                1,
                b"ERS",
                format_args!(
                    "Progress values out of range: spine={spine} page={page} count={count}"
                ),
                &[],
            );
            return false;
        }
        let Some(cache) = self.cache_path(access, b"") else {
            return false;
        };
        if !super::persistence::save_progress(self.leaves, cache.bytes(), &data[..size as usize]) {
            return false;
        };
        self.model(|state| state.fallback_spine = -1);
        self.loop_log_formatted(
            0,
            b"ERS",
            format_args!(
                "Progress saved: spine={spine} offset={} page={page}",
                offset.unwrap_or(0)
            ),
            &[],
        );
        true
    }

    pub(super) fn remember_offset(&self, access: &ResourceAccess<'_>) {
        #[cfg(feature = "app-test")]
        if let Some(hooks) = self.menu_hooks {
            unsafe { (hooks.remember)(hooks.context) };
            return;
        }
        #[cfg(feature = "app-test")]
        if let Some(hook) = self.settings_overrides {
            unsafe { (hook.remember)(hook.context) };
            return;
        }
        self.model(|state| state.cached.offset = None);
        let Some(section) = self.section(access) else {
            return;
        };
        let page = self.model(|state| state.current.page);
        if page >= 0 && page < i32::from(unsafe { ReaderSection::page_count(section) }) {
            if let Some(offset) = unsafe { ReaderSection::offset_for_page(section, page as u16) } {
                self.model(|state| state.cached.offset = Some(offset));
            }
        }
    }
}
