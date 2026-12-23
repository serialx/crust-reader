use super::render_resources::physical::Query;
use super::session_section::Section as ReaderSection;
use super::{abi, EpubSession};
use core::mem::MaybeUninit;
use xp_ui::reader::{
    BACKGROUND_BUILD_MIN_MAX_ALLOC, PARTIAL_REBUILD_START_MARGIN, RENDER_MIN_FREE_HEAP,
};

impl EpubSession {
    pub(super) fn loop_radio_after(&self) {
        if !self.model(|state| state.facts.radio_released) {
            return;
        }
        let Some(access) = self.try_resources() else {
            return;
        };
        if !self
            .section(&access)
            .is_some_and(|section| unsafe { ReaderSection::building(section) })
        {
            self.model(|state| state.facts.radio_released = false);
            unsafe { self.leaves.radio_after_paint() };
        }
    }

    pub(super) fn loop_link_note(&self) {
        let Some(_access) = self.try_resources() else {
            return;
        };
        // The historical loop oracle substitutes its own drawn-note state.
        #[cfg(feature = "app-test")]
        if let Some(hooks) = self.loop_hooks {
            let note = self.radio_status().note;
            if unsafe { (hooks.link_repaint)(hooks.context, note) != 0 } {
                self.request_update();
            }
            return;
        }
        // The render lock keeps the drawn slot stable across the status leaf.
        let Some(drawn) = self.model(|state| state.link_note_drawn) else {
            return;
        };
        if drawn != self.radio_status().note {
            self.model(|state| state.link_note_drawn = None);
            self.request_update();
        }
    }

    fn loop_framebuffer(&self) -> bool {
        let value = self.overlay_geometry().has_framebuffer != 0;
        #[cfg(feature = "app-test")]
        if let Some(hooks) = self.loop_hooks {
            unsafe { (hooks.framebuffer)(hooks.context, u8::from(value)) };
        }
        value
    }

    fn loop_font_cache(&self) -> bool {
        let value = self.overlay_geometry().has_font_cache != 0;
        #[cfg(feature = "app-test")]
        if let Some(hooks) = self.loop_hooks {
            unsafe { (hooks.font_cache)(hooks.context, u8::from(value)) };
        }
        value
    }

    pub(super) fn loop_prewarm(&self) {
        let Some(access) = self.try_resources() else {
            return;
        };
        let Some(section) = self.section(&access) else {
            return;
        };
        if unsafe { ReaderSection::building(section) }
            || !self.loop_framebuffer()
            || self.model(|s| {
                s.last_render_ms == 0
                    || !matches!(s.overlay, super::state::Overlay::Page)
                    || s.manual_turn != 0
            })
        {
            return;
        }
        let (page, offset, backward, completed) = self.model(|s| {
            if s.idle_prewarm.spine != s.current.spine || s.idle_prewarm.page != s.current.page {
                s.idle_backward = s.current.page > 0
                    && (s.current.spine, s.current.page)
                        < (s.idle_prewarm.spine, s.idle_prewarm.page);
                s.idle_prewarm = s.current;
                s.idle_offset = 0;
            }
            (
                s.current.page,
                s.idle_offset,
                s.idle_backward,
                s.last_render_ms,
            )
        });
        #[cfg(feature = "vector-fonts")]
        let vector = unsafe {
            let owner = self.resources.font_owner.get();
            !owner.is_null() && crate::font_vector::owns(owner.cast(), self.settings(true).font)
        };
        #[cfg(not(feature = "vector-fonts"))]
        let vector = false;
        if offset >= if vector { 5 } else { 1 }
            || (!vector && unsafe { (self.runtime.now_ms)() }.wrapping_sub(completed) <= 400)
        {
            return;
        }
        #[cfg(not(feature = "app-test"))]
        {
            let mut facts = MaybeUninit::uninit();
            let facts = unsafe {
                self.leaves.input_facts(facts.as_mut_ptr());
                facts.assume_init()
            };
            if facts.raw_held != 0
                || facts.raw_edges != 0
                || facts.touch != 0 && unsafe { (self.leaves.input_raw_contact)() } != 0
            {
                return;
            }
        }
        if self.physical_query(&access, Query::FreeHeap) <= RENDER_MIN_FREE_HEAP
            || self.physical_query(&access, Query::MaxBlock) <= BACKGROUND_BUILD_MIN_MAX_ALLOC
        {
            return;
        }
        let step = i32::from(offset) + 1;
        let next = if backward { page - step } else { page + step };
        if next < 0 || next >= i32::from(unsafe { ReaderSection::page_count(section) }) {
            self.model(|s| s.idle_offset = 5);
            return;
        }
        let Some(page) = (unsafe { self.load_page(section, next) }) else {
            self.model(|s| s.idle_offset = 5);
            return;
        };
        if !self.loop_font_cache() {
            return;
        }
        let started = unsafe { (self.runtime.now_ms)() };
        let Some(prewarm) = self.idle_prewarm(&access) else {
            return;
        };
        page.borrow()
            .paint(self.leaves, self.settings(true).font, 0, 0);
        prewarm.finish_scan();
        self.model(|s| s.idle_offset = offset + 1);
        if unsafe { (self.leaves.log_enabled)(0) } != 0 {
            let elapsed = unsafe { (self.runtime.now_ms)() }.wrapping_sub(started);
            self.loop_log(
                format_args!("Idle prewarm: page {} in {}ms", next, elapsed),
                &[],
            );
        }
    }

    pub(super) fn loop_partial_build(&self) {
        let Some(access) = self.try_resources() else {
            return;
        };
        let Some(section) = self.section(&access) else {
            return;
        };

        if unsafe { ReaderSection::building(section) }
            || unsafe { !ReaderSection::partial(section) }
            || self.model(|state| state.viewport.0 == 0 || state.partial_start_failed)
            || unsafe { self.leaves.radio_holds_heap() } != 0
            || self
                .model(|state| state.current.page)
                .wrapping_add(PARTIAL_REBUILD_START_MARGIN)
                < i32::from(unsafe { ReaderSection::page_count(section) })
        {
            return;
        }
        self.release_idle_strips(&access);
        let (width, height) = self.model(|state| state.viewport);
        let mut spec = MaybeUninit::<abi::XpEpubRenderSpec>::uninit();
        unsafe {
            self.leaves.settings_render_spec(
                self.resources.font_owner,
                width,
                height,
                spec.as_mut_ptr(),
            )
        };
        let started =
            unsafe { ReaderSection::launch(section, &spec.assume_init(), None, self.runtime) };
        self.publish_section(&access);
        if !started {
            self.model(|state| state.partial_start_failed = true);
            self.loop_log_parts(1, &[b"Failed to start deferred partial extension build"]);
        } else if unsafe { (self.leaves.log_enabled)(0) } != 0 {
            let page = self.model(|state| state.current.page);
            let count = unsafe { ReaderSection::page_count(section) };
            self.loop_log(
                format_args!(
                    "Reader near partial watermark ({}/{}), resuming extension build",
                    page, count
                ),
                &[],
            );
        }
    }
}
