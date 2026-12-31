#![allow(unsafe_code)]
//! The reader owns the pending window until the child and its popup both exist.
//! Definitions retain their own pages. In either case the words borrow terminated
//! strings from immutable packed pages until the child is dropped.
extern crate alloc;
use super::{
    definition_owned::DefinitionSession, definition_physical::SelectionPosition, ReaderChildResult,
};
use crate::app::{
    self, abi,
    epub::{
        abi::{XpEpubLeaves, XpEpubSelectionArgs},
        child::{SelectionPages, PAGE_WINDOW, SELECTION_DEFINITION, SELECTION_LOOKUP},
        page_view::View,
    },
    stable_owner::{allocate, StableOwner},
    sync::ModelCell,
    RenderGuard,
};
use alloc::vec::Vec;
use core::{
    cell::UnsafeCell,
    ffi::{c_void, CStr},
    ptr::{self, NonNull},
};
use xp_ui::{
    dictionary::selection::{self, Layout, Painted, State, Word},
    model::Input,
    runtime::SceneGate,
    scene::Command,
};

#[cfg(not(feature = "app-test"))]
impl XpEpubLeaves {
    fn sample_selection(&self, out: &mut selection::Layout) {
        app::reader_layout::selection(out);
    }
}

mod result;
mod words;
#[cfg(all(crust_shipping, not(feature = "app-test")))]
use super::selection_render;
pub(crate) use result::Selection;

#[derive(Default)]
struct Model {
    state: State,
    gate: SceneGate,
    touch: bool,
}
struct Frame {
    rendered: UnsafeCell<State>,
    layout: UnsafeCell<Layout>,
    painted: UnsafeCell<Painted>,
    next: UnsafeCell<Painted>,
    // Replay reads the publication in the command tail during a frame loan.
    commands: UnsafeCell<[Command; 20]>,
}
// Entry fills font and words under the parent guard. They stay immutable
// until destruction. RenderLock serializes frame loans, replay and popup
// input. A button poll can run during painting, so it uses only the model.
pub(crate) struct Clip {
    model: ModelCell<Model>,
    frame: Frame,
    words: UnsafeCell<Vec<Word>>,
    font: UnsafeCell<i32>,
    popup: NonNull<c_void>,
    // The popup writes only on confirmation. Its callback dies before this stable owner.
    confirmed: UnsafeCell<bool>,
    leaves: &'static XpEpubLeaves,
    args: XpEpubSelectionArgs,
    pages: Pages,
    pub(super) result: UnsafeCell<Option<ReaderChildResult>>,
}
impl Drop for Clip {
    fn drop(&mut self) {
        unsafe { (self.leaves.popup_close)(self.popup.as_ptr()) }
    }
}
enum Pages {
    Book(SelectionPages),
    // App keeps this stable parent suspended until the child has been destroyed.
    Definition {
        parent: NonNull<DefinitionSession>,
        first: i32,
        restore: [u16; 2],
    },
}
impl Pages {
    unsafe fn get(&self, index: usize) -> Option<View<'_>> {
        match self {
            Self::Book(pages) => Some(pages.0.get(index)?.as_ref()?.borrow()),
            Self::Definition { parent, first, .. } => {
                let parent = parent.as_ref();
                let bytes =
                    (parent.physical.page_bytes)(parent.payload.get(), *first + index as i32);
                if bytes.len == 0 {
                    return None;
                }
                Some(View::Arena(core::slice::from_raw_parts(
                    bytes.data, bytes.len,
                )))
            }
        }
    }
}
impl Clip {
    pub(in crate::app::epub) fn try_new(
        runtime: &'static abi::Runtime,
        leaves: &'static XpEpubLeaves,
        pages: &mut SelectionPages,
        args: XpEpubSelectionArgs,
    ) -> Option<StableOwner<Self>> {
        Self::create(runtime, leaves, args, || {
            Pages::Book(SelectionPages(pages.0.each_mut().map(Option::take)))
        })
    }
    pub(super) unsafe fn definition(
        runtime: &'static abi::Runtime,
        leaves: &'static XpEpubLeaves,
        parent: &DefinitionSession,
        first: i32,
        restore: SelectionPosition,
        x: i32,
        y: i32,
    ) -> Option<StableOwner<Self>> {
        let body = parent.body();
        let args = XpEpubSelectionArgs {
            left: body.x.into(),
            top: body.y.into(),
            x,
            y,
            mode: SELECTION_DEFINITION,
            restore: restore.valid,
            anchor: restore.start_word,
            cursor: restore.end_word,
        };
        Self::create(runtime, leaves, args, || Pages::Definition {
            parent: NonNull::from(parent),
            first,
            restore: [restore.start_page, restore.end_page],
        })
    }
    fn create(
        runtime: &'static abi::Runtime,
        leaves: &'static XpEpubLeaves,
        args: XpEpubSelectionArgs,
        pages: impl FnOnce() -> Pages,
    ) -> Option<StableOwner<Self>> {
        unsafe {
            let popup = NonNull::new((leaves.popup_open)())?;
            let child = allocate(|out: *mut Self| {
                ptr::addr_of_mut!((*out).model).write(ModelCell::new(Model::default(), runtime));
                // Frame contains only integer fields and POD commands.
                ptr::addr_of_mut!((*out).frame).write_bytes(0, 1);
                ptr::addr_of_mut!((*out).words).write(UnsafeCell::new(Vec::new()));
                ptr::addr_of_mut!((*out).font).write(UnsafeCell::new(0));
                ptr::addr_of_mut!((*out).args).write(args);
                ptr::addr_of_mut!((*out).popup).write(popup);
                ptr::addr_of_mut!((*out).confirmed).write(UnsafeCell::new(false));
                ptr::addr_of_mut!((*out).leaves).write(leaves);
                ptr::addr_of_mut!((*out).result).write(UnsafeCell::new(None));
                ptr::addr_of_mut!((*out).pages).write(pages());
            });
            if child.is_none() {
                (leaves.popup_close)(popup.as_ptr());
            }
            child.map(StableOwner::from)
        }
    }

    #[inline(never)]
    unsafe fn dictionary(&self) -> bool {
        #[cfg(all(crust_shipping, not(feature = "app-test")))]
        {
            // SelectionIo::Directory checks size and alignment in C++.
            // Its four HalFile handles live only for this registry call.
            let mut context = core::mem::MaybeUninit::<[usize; 64]>::uninit();
            let storage = context.as_mut_ptr().cast();
            let mut registry = core::mem::MaybeUninit::uninit();
            // SAFETY: the native owner constructs both directory pairs here and
            // lends their registry only until the matching close below.
            selection_render::xp_selection_directory(storage, registry.as_mut_ptr());
            let name = crate::settings::table::record()
                .field(xp_ui::settings::table::record::at::dictionaryName);
            let found = registry
                .assume_init_ref()
                .resolve(CStr::from_ptr(name.cast()).to_bytes());
            selection_render::xp_selection_close(storage);
            found
        }
        #[cfg(not(all(crust_shipping, not(feature = "app-test"))))]
        false
    }
    #[inline(never)]
    pub(in crate::app) unsafe fn enter(&self, resources: &abi::Resources) -> bool {
        let definition = matches!(self.pages, Pages::Definition { .. });
        let hidden = !definition && !self.dictionary();
        let font = self.leaves.settings(resources.font_owner, true).font;
        *self.font.get() = font;
        let layout = &mut *self.frame.layout.get();
        self.leaves.sample_selection(layout);
        layout.lookup_hidden = hidden as u8;
        layout.line_height = resources.line_height(font) as i16;
        let words = &mut *self.words.get();
        let extracted = words::extract(self, resources, font, words);
        if !extracted && definition {
            #[cfg(all(crust_shipping, not(feature = "app-test")))]
            {
                use xp_core::i18n::ids::*;
                selection_render::xp_selection_error(
                    self.popup.as_ptr(),
                    resources.translate(STR_DICT_LOW_MEMORY).data,
                    resources.translate(STR_BACK).data,
                    self.confirmed.get(),
                );
            }
            self.model.with(|m| m.touch = layout.touch != 0);
            app::request_update();
            return true;
        }
        if !extracted || words.is_empty() {
            self.log(b"No selectable words on current page");
            return false;
        }
        let mut first = -1;
        let mut last = -1;
        if self.args.restore != 0 {
            let [start, end] = match self.pages {
                Pages::Book(_) => [0, 0],
                Pages::Definition { restore, .. } => restore,
            };
            for (i, w) in words.iter().enumerate() {
                if u16::from(w.pageOffset) == start && w.pageWordIndex == self.args.anchor {
                    first = i as i32;
                }
                if u16::from(w.pageOffset) == end && w.pageWordIndex == self.args.cursor {
                    last = i as i32;
                }
            }
        }
        let mut state = State::init(
            words,
            self.args.mode,
            layout.screen.w.into(),
            // A book lookup returns to the cursor so Confirm can start a new range.
            if self.args.mode == SELECTION_LOOKUP {
                -1
            } else {
                first
            },
            last,
        );
        if self.args.x >= 0 {
            state.range_start = -1;
            let mut event = selection::Input::default();
            event.tap = 1;
            event.input.touch_x = self.args.x as i16;
            event.input.touch_y = self.args.y as i16;
            let effect = state.update(words, layout, event);
            state.ignore_touch = 1;
            if self.apply(resources, &state, words, effect) {
                return false;
            }
        }
        self.model.with(|m| {
            m.state = state;
            m.touch = layout.touch != 0;
        });
        app::request_update();
        true
    }

    unsafe fn log(&self, message: &[u8]) {
        self.leaves.log_line(
            1,
            abi::Text::from_bytes(b"CLIP"),
            abi::Text::from_bytes(message),
        );
    }
    unsafe fn finish(&self, value: Option<Selection>) -> bool {
        *self.result.get() = Some(ReaderChildResult::Clip(value));
        true
    }
    unsafe fn apply(
        &self,
        resources: &abi::Resources,
        state: &State,
        words: &[Word],
        effect: selection::Update,
    ) -> bool {
        if effect.invalidate != 0 {
            app::request_update();
        }
        match effect.kind {
            selection::CANCEL => self.finish(None),
            selection::CONFIRMED => {
                let (first, last) = state.bounds();
                let span = &words[first..=last];
                #[cfg(all(crust_shipping, not(feature = "app-test")))]
                let low = selection_render::low_memory(self.leaves, span.len());
                #[cfg(not(all(crust_shipping, not(feature = "app-test"))))]
                let low = false;
                if !low {
                    if let Some(selected) = Selection::from_words(
                        span,
                        effect.action,
                        state.selected < state.range_start,
                        |i| {
                            // SAFETY: extract keeps the NUL-terminated page words in
                            // visual order. Clip retains their pages through this copy.
                            unsafe { CStr::from_ptr(span[i].text) }
                        },
                    ) {
                        return self.finish(Some(selected));
                    }
                }
                #[cfg(all(crust_shipping, not(feature = "app-test")))]
                {
                    use xp_core::i18n::ids::*;
                    let label = |id| resources.translate(id).data;
                    selection_render::xp_selection_error(
                        self.popup.as_ptr(),
                        label(if low {
                            STR_MEMORY_ERROR
                        } else {
                            STR_CLIPPING_TOO_LONG
                        }),
                        label(STR_BACK),
                        self.confirmed.get(),
                    );
                }
                app::request_update();
                false
            }
            _ => false,
        }
    }
    pub(super) unsafe fn active(&self) -> bool {
        (self.leaves.popup_active)(self.popup.as_ptr()) != 0
    }
    unsafe fn buttons(&self, _buttons: u8) {
        #[cfg(all(crust_shipping, not(feature = "app-test")))]
        if selection_render::xp_selection_buttons(self.popup.as_ptr(), _buttons) {
            app::request_update();
        }
    }
    fn touch(&self, _event: &mut selection::Input, _ignore: bool, _dragging: bool) {
        #[cfg(all(crust_shipping, not(feature = "app-test")))]
        selection_render::touch(_event, _ignore, _dragging);
    }
    unsafe fn rejected(&self, input: &Input, drain: bool) -> Option<bool> {
        let (a, failed) = self.model.with(|m| (m.gate.input(input), m.gate.failed()));
        if a.retry {
            app::request_update();
        }
        if !a.consume {
            return None;
        }
        let mut done = false;
        if failed && input.released & xp_ui::model::BACK != 0 {
            if self.active() {
                self.buttons(selection::BACK);
            } else {
                done = self.finish(None);
            }
        }
        if drain {
            let mut event = selection::Input::default();
            self.touch(&mut event, true, false);
            if event.held == 0 {
                self.model.with(|m| m.state.ignore_touch = 0);
            }
        }
        Some(done)
    }
    #[inline(never)]
    pub(in crate::app) unsafe fn input(
        &self,
        runtime: &'static abi::Runtime,
        resources: &abi::Resources,
        input: Input,
        home: bool,
    ) -> bool {
        if home {
            return self.finish(None);
        }
        if self.model.with(|m| m.gate.needs_input()) {
            if let Some(done) = self.rejected(&input, true) {
                return done;
            }
        }
        // Dismissing the entry error with Back cancels on the next input pass.
        if (*self.words.get()).is_empty() && !self.active() {
            return self.finish(None);
        }
        let touch = self.model.with(|m| m.touch);
        let token = if touch {
            (runtime.render_lock)()
        } else {
            if !self.model.with(|m| m.state.poll(input)) {
                self.log(b"Selection button queue full");
            }
            (runtime.render_try_lock)()
        };
        if token.is_null() {
            return false;
        }
        let _lock = RenderGuard { token, runtime };
        if self.model.with(|m| m.gate.failed()) {
            return self.rejected(&input, touch).unwrap_or(false);
        }
        let words = &*self.words.get();
        let mut state = self.model.with(|m| m.state);
        let done = loop {
            let (effect, stop) = if touch {
                let popup = self.leaves.popup_input(self.popup);
                if popup.changed != 0 {
                    app::request_update();
                }
                if popup.consumed != 0 {
                    break false;
                }
                let mut event = selection::Input {
                    input,
                    ..Default::default()
                };
                self.touch(&mut event, state.ignore_touch != 0, state.dragging != 0);
                (state.update(words, &*self.frame.layout.get(), event), true)
            } else {
                let buttons = state.dequeue();
                if buttons == 0 {
                    break false;
                }
                if self.active() {
                    self.buttons(buttons);
                    break false;
                }
                (
                    state.buttons(words, buttons),
                    buttons & (selection::BACK | selection::CONFIRM) != 0,
                )
            };
            if self.apply(resources, &state, words, effect) {
                break true;
            }
            if stop {
                break false;
            }
        };
        self.model.with(|m| m.state = state);
        done || (words.is_empty() && *self.confirmed.get() && self.finish(None))
    }
    pub(in crate::app) unsafe fn exit(&self) {
        #[cfg(all(
            crust_shipping,
            feature = "display-uc8253",
            not(feature = "reader-strips"),
            not(feature = "app-test")
        ))]
        {
            super::lookup_bands::forget_options(self.parent_storage(), self.popup.as_ptr());
            selection_render::xp_selection_forget(self.storage());
        }
    }
    pub(in crate::app) unsafe fn render(&self) -> bool {
        #[cfg(all(crust_shipping, not(feature = "app-test")))]
        selection_render::render(self);
        true
    }
}

#[cfg(all(crust_shipping, not(feature = "app-test")))]
impl Clip {
    /// RenderLock excludes other work loans. Entry has finished and the suspended
    /// parent keeps definition pages live until after the selector exits.
    pub(super) unsafe fn loan(&self, replay: bool) -> selection_render::Frame<'_> {
        let state = &mut *self.frame.rendered.get();
        let layout = &mut *self.frame.layout.get();
        let painted = &mut *self.frame.painted.get();
        if !replay {
            *state = self.model.with(|m| m.state);
            let old = *layout;
            self.leaves.sample_selection(layout);
            layout.lookup_hidden = old.lookup_hidden;
            layout.line_height = old.line_height;
        }
        let index = if replay { painted.page } else { state.page };
        let page = self.pages.get(index as usize).unwrap().arena();
        let words = &*self.words.get();
        selection_render::Frame {
            source: self,
            state,
            layout,
            words,
            bytes: page,
            font: *self.font.get(),
            left: self.args.left,
            top: self.args.top,
            painted,
            next: &mut *self.frame.next.get(),
        }
    }
    pub(super) unsafe fn dialog(&self) -> *mut c_void {
        if !self.active() {
            return ptr::null_mut();
        }
        (*self.frame.painted.get()).valid = 0;
        self.popup.as_ptr()
    }
    pub(super) unsafe fn gate(&self, success: bool) {
        self.model.with(|m| {
            if success {
                m.gate.publish(true);
                return;
            }
            if cfg!(feature = "band-only") {
                m.gate.reject_until_input();
            } else {
                m.gate.reject();
            }
            let state = &mut m.state;
            state.pending_count = 0;
            state.dragging = 0;
            state.repeating = 0;
            state.moved = 0;
            state.last_repeat = 0;
            state.dwell_since = 0;
            state.dwell_index = -1;
            (*self.frame.painted.get()).valid = 0;
        });
    }
    #[cfg(all(feature = "display-uc8253", not(feature = "reader-strips")))]
    pub(super) unsafe fn parent_storage(&self) -> *const c_void {
        match self.pages {
            Pages::Book(_) => ptr::null(),
            Pages::Definition { parent, .. } => {
                ptr::addr_of!((*parent.as_ref().frame.get()).commands).cast()
            }
        }
    }
    pub(super) fn commands(&self) -> *mut Command {
        self.frame.commands.get().cast()
    }
    #[cfg(all(feature = "display-uc8253", not(feature = "reader-strips")))]
    pub(super) fn storage(&self) -> *mut c_void {
        // The last three of the twenty slots hold the published band source.
        self.commands().wrapping_add(17).cast()
    }
}
