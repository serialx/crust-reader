#![allow(unsafe_code)]
use super::{
    definition_owned::{DefinitionSession, HistoryEntry, Navigation, PayloadSlot},
    definition_physical::SelectionPosition,
    definition_text::OwnedText,
    owned::Fixed,
};
use crate::app::{
    abi,
    epub::abi::{XpEpubHeap, XpEpubLeaves},
    RenderGuard,
};
use core::{fmt::Write, mem};
use xp_core::i18n::ids::*;

impl DefinitionSession {
    pub(in crate::app) fn lock(runtime: &'static abi::Runtime) -> RenderGuard {
        let token = unsafe { (runtime.render_lock)() };
        assert!(!token.is_null());
        RenderGuard { token, runtime }
    }
    pub(super) fn message(&self, id: u16, runtime: &abi::Runtime) {
        let now = unsafe { (runtime.now_ms)() };
        self.model.with(|model| {
            model.state.message = id;
            model.state.message_time = now;
            model.state.message_visible = 1;
        });
        crate::app::request_update();
    }
    pub(in crate::app) unsafe fn enter(
        &self,
        runtime: &abi::Runtime,
        leaves: &XpEpubLeaves,
        fonts: abi::FontOwner,
    ) {
        unsafe { Self::activity_log(leaves, true) };
        if let Some(view) = unsafe { self.prepare(PayloadSlot::Current, false, leaves, fonts) } {
            self.publish_payload(view, 0);
        } else {
            self.model.with(|model| model.state.failed = 1);
            self.message(STR_DICT_LOW_MEMORY, runtime);
        }
        crate::app::request_update();
    }
    pub(in crate::app) unsafe fn exit(&self, leaves: &XpEpubLeaves, fonts: abi::FontOwner) {
        unsafe { Self::activity_log(leaves, false) };
        unsafe { leaves.font_release(fonts) };
    }
    pub(in crate::app) unsafe fn selection_failed(&self, runtime: &abi::Runtime) {
        unsafe { (self.physical.selection_release)(self.payload.get()) };
        self.message(STR_DICT_LOW_MEMORY, runtime);
    }
    /// Caller excludes rendering while creating the Page loan. App owns the returned child.
    #[inline(never)]
    pub(super) unsafe fn selection(
        &self,
        runtime: &'static abi::Runtime,
        leaves: &'static XpEpubLeaves,
        fonts: abi::FontOwner,
        x: i32,
        y: i32,
    ) -> Option<crate::app::stable_owner::StableOwner<super::clip::Clip>> {
        let _guard = Self::lock(runtime);
        let (rejected, page, styled) = self
            .model
            .with(|model| (model.gate.failed(), model.state.page, model.styled));
        if rejected {
            crate::app::request_update();
            return None;
        }
        let nav = unsafe { &mut *self.navigation.get() };
        if nav.selection.valid == 0 || x >= 0 {
            nav.selection_page = page;
            nav.selection.valid = 0;
        }
        if !styled && unsafe { self.build_selection(leaves, fonts, nav.selection_page) }.is_none() {
            unsafe { Self::log(leaves, 1, b"Cannot allocate plain definition selection") };
            unsafe { self.selection_failed(runtime) };
            return None;
        }
        // Styled pages are indexed in the full payload. Plain pages are already windowed.
        let first = if styled { nav.selection_page } else { 0 };
        let child = unsafe {
            super::clip::Clip::definition(runtime, leaves, self, first, nav.selection, x, y)
        };
        if child.is_none() {
            unsafe { self.selection_failed(runtime) };
        }
        child
    }
    /// Called after child destruction, parent publication and RenderLock release.
    /// The owned result keeps its text live throughout this synchronous call.
    #[inline(never)]
    pub(in crate::app) unsafe fn selection_result(
        &self,
        runtime: &abi::Runtime,
        leaves: &XpEpubLeaves,
        result: Option<&abi::XpAppClipResult>,
    ) {
        unsafe { (self.physical.selection_release)(self.payload.get()) };
        let Some(selected) = result else { return };
        let nav = unsafe { &mut *self.navigation.get() };
        nav.selection = SelectionPosition {
            start_page: selected.start_page_offset,
            end_page: selected.end_page_offset,
            start_word: selected.start_word,
            end_word: selected.end_word,
            valid: 1,
            reserved: [0; 3],
        };
        let full = self.model.with(|model| {
            model.state.page = nav.selection_page + i32::from(selected.end_page_offset);
            model.state.history_depth == 16
        });
        if full {
            self.message(STR_DICT_HISTORY_FULL, runtime);
            return;
        }
        let mut heap = XpEpubHeap {
            free_bytes: 0,
            largest_block: 0,
        };
        unsafe { (self.physical.heap)(&mut heap) };
        let text = selected.text.bytes;
        // Native admission checks largest first, after releasing temporary selection Pages.
        if (heap.largest_block as usize) < text.len + 1
            || (heap.free_bytes as usize) < text.len + 8192
        {
            unsafe { self.selection_low_memory(runtime, leaves, text.len) };
            return;
        }
        let bytes = if text.len == 0 {
            &[]
        } else {
            unsafe { core::slice::from_raw_parts(text.data, text.len) }
        };
        if !nav.pending.assign(bytes) {
            unsafe { self.selection_low_memory(runtime, leaves, text.len) };
        }
    }
    #[inline(never)]
    unsafe fn selection_low_memory(
        &self,
        runtime: &abi::Runtime,
        leaves: &XpEpubLeaves,
        length: usize,
    ) {
        let mut message = Fixed::<80>::new();
        let _ = write!(
            message,
            "Low heap for lookup text ({} bytes)",
            length.wrapping_add(1)
        );
        unsafe { leaves.log_line(1, abi::Text::from_bytes(b"DICT"), message.wire()) };
        self.message(STR_DICT_LOW_MEMORY, runtime);
    }
    unsafe fn activity_log(leaves: &XpEpubLeaves, entering: bool) {
        if unsafe { leaves.log_on(0) } != 0 {
            let message: &[u8] = if entering {
                b"Entering activity: DictionaryDefinition"
            } else {
                b"Exiting activity: DictionaryDefinition"
            };
            unsafe {
                leaves.log_line(
                    0,
                    abi::Text::from_bytes(b"ACT"),
                    abi::Text::from_bytes(message),
                )
            };
        }
    }
    unsafe fn log(leaves: &XpEpubLeaves, level: u8, bytes: &[u8]) {
        unsafe {
            leaves.log_line(
                level,
                abi::Text::from_bytes(b"DICT"),
                abi::Text::from_bytes(bytes),
            )
        };
    }
    #[inline(never)]
    unsafe fn log_heap(leaves: &XpEpubLeaves) {
        let mut heap = XpEpubHeap {
            free_bytes: 0,
            largest_block: 0,
        };
        unsafe { (leaves.heap_snapshot)(&mut heap) };
        let mut message = Fixed::<96>::new();
        let _ = write!(
            message,
            "Navigation after release: free={} largest={}",
            heap.free_bytes, heap.largest_block
        );
        unsafe { leaves.log_line(0, abi::Text::from_bytes(b"DICT"), message.wire()) };
    }
    unsafe fn find(&self, slot: PayloadSlot, word: &OwnedText) -> Result<(), u8> {
        // SAFETY: the candidate slot is exclusive until commit or release.
        let result = unsafe {
            crate::dictionary::nested(
                self.payload.get().cast(),
                slot as u8,
                self.lookup.cast(),
                word.view(),
            )
        };
        if result == 0 {
            Ok(())
        } else {
            Err(result)
        }
    }
    unsafe fn recover(
        &self,
        nav: &mut Navigation,
        restore_styled: Option<bool>,
        error: u16,
        fonts: abi::FontOwner,
        runtime: &abi::Runtime,
        leaves: &XpEpubLeaves,
    ) {
        nav.pending.clear();
        unsafe {
            (self.physical.payload_release)(self.payload.get(), PayloadSlot::Candidate as u8, 0);
            leaves.font_release(fonts);
        }
        let Some(styled) = restore_styled else {
            unsafe {
                Self::log(
                    leaves,
                    1,
                    b"Cannot restore previous definition; leaving lookup",
                );
                *self.result.get() = Some(false);
            }
            return;
        };
        let page = self.model.with(|model| model.state.page);
        let restored = unsafe { self.find(PayloadSlot::Current, &nav.query) }
            .ok()
            .and_then(|()| unsafe { self.prepare(PayloadSlot::Current, !styled, leaves, fonts) });
        if let Some(view) =
            restored.filter(|view| (view.styled != 0) == styled && page < view.pages)
        {
            self.publish_payload(view, page);
            self.message(error, runtime);
        } else {
            unsafe {
                Self::log(
                    leaves,
                    1,
                    b"Cannot recover current definition after failed lookup",
                );
                *self.result.get() = Some(false);
            }
        }
    }
    fn cancel_pending_if_rejected(&self, nav: &mut Navigation, back: bool) -> bool {
        if !back && self.model.with(|model| model.gate.failed()) {
            nav.pending.clear();
            crate::app::request_update();
            true
        } else {
            false
        }
    }
    #[inline(never)]
    pub(super) unsafe fn navigate(
        &self,
        back: bool,
        runtime: &'static abi::Runtime,
        leaves: &XpEpubLeaves,
        fonts: abi::FontOwner,
    ) {
        // SAFETY: only the loop edits navigation. The paint task reads the
        // published model and payload, never this pending word or history.
        let nav = unsafe { &mut *self.navigation.get() };
        {
            let _guard = Self::lock(runtime);
            if self.cancel_pending_if_rejected(nav, back) {
                return;
            }
            self.message(STR_DICT_LOOKING_UP, runtime);
        }
        unsafe { (leaves.child_selection_physical.wait_paint)() };
        let _guard = Self::lock(runtime);
        if self.cancel_pending_if_rejected(nav, back) {
            return;
        }
        let (state, styled) = self.model.with(|model| {
            model.state.message_visible = 0;
            (model.state, model.styled)
        });
        unsafe {
            (self.physical.payload_release)(self.payload.get(), PayloadSlot::Current as u8, 1);
            leaves.font_release(fonts);
            if leaves.log_on(0) != 0 {
                Self::log_heap(leaves);
            }
        }
        // A failed Back exits. Only a failed forward lookup restores the current page.
        let restore_styled = (!back).then_some(styled);
        let depth = usize::from(state.history_depth);
        let word = if back {
            &nav.history[depth - 1].query
        } else {
            &nav.pending
        };
        if let Err(result) = unsafe { self.find(PayloadSlot::Candidate, word) } {
            let error = match result {
                1 => STR_DICT_NOT_FOUND,
                2 => STR_DICT_LOW_MEMORY,
                3 => STR_DICT_DECOMPRESS_ERROR,
                _ => STR_DICT_READ_FAILED,
            };
            unsafe { self.recover(nav, restore_styled, error, fonts, runtime, leaves) };
            return;
        }
        let plain = back && !nav.history[depth - 1].styled;
        let Some(view) = (unsafe { self.prepare(PayloadSlot::Candidate, plain, leaves, fonts) })
        else {
            unsafe {
                self.recover(
                    nav,
                    restore_styled,
                    STR_DICT_LOW_MEMORY,
                    fonts,
                    runtime,
                    leaves,
                )
            };
            return;
        };
        let page;
        if back {
            let previous = &mut nav.history[depth - 1];
            if previous.styled != (view.styled != 0) || previous.page >= view.pages {
                unsafe {
                    Self::log(leaves, 1, b"Cannot restore definition layout");
                    self.recover(
                        nav,
                        restore_styled,
                        STR_DICT_RESTORE_FAILED,
                        fonts,
                        runtime,
                        leaves,
                    );
                }
                return;
            }
            nav.query = mem::take(&mut previous.query);
            page = previous.page;
            nav.selection_page = previous.selection_page;
            nav.selection = previous.selection;
        } else {
            nav.history[depth] = HistoryEntry {
                query: mem::take(&mut nav.query),
                page: state.page,
                selection_page: nav.selection_page,
                selection: nav.selection,
                styled,
            };
            nav.query = mem::take(&mut nav.pending);
            nav.selection_page = 0;
            nav.selection = SelectionPosition::default();
            page = 0;
        }
        nav.pending.clear();
        unsafe { (self.physical.payload_commit)(self.payload.get()) };
        self.publish_payload(view, page);
        self.model.with(|model| {
            model.state.history_depth = if back {
                state.history_depth - 1
            } else {
                state.history_depth + 1
            }
        });
        crate::app::request_update();
    }
}
