//! The reader owns the pending window until the child and its popup both exist.
//! Once entered, words borrow terminated strings from those same immutable pages.
extern crate alloc;
use super::ReaderChildResult;
use crate::app::{
    self, abi,
    epub::{
        abi::{XpEpubLeaves, XpEpubSelectionArgs},
        child::SelectionPages,
        EpubSession,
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

mod result;
mod words;
#[cfg(all(target_os = "none", not(feature = "app-test")))]
use super::selection_render::{self, XP_CLIP_SELECTION as IO};
pub(crate) use result::Selection;

#[derive(Default)]
struct Model {
    state: State,
    gate: SceneGate,
    touch: bool,
}
struct Frame {
    rendered: State,
    layout: Layout,
    painted: Painted,
    next: Painted,
    commands: [Command; 20],
}
// Entry fills font and words under the parent guard. They stay immutable
// until destruction. RenderLock serializes frame loans, replay and popup
// input. A button poll can run during painting, so it uses only the model.
pub(crate) struct Clip {
    model: ModelCell<Model>,
    frame: UnsafeCell<Frame>,
    words: UnsafeCell<Vec<Word>>,
    font: UnsafeCell<i32>,
    popup: NonNull<c_void>,
    leaves: &'static XpEpubLeaves,
    args: XpEpubSelectionArgs,
    pages: SelectionPages,
    pub(super) result: UnsafeCell<Option<ReaderChildResult>>,
}
impl Drop for Clip {
    fn drop(&mut self) {
        unsafe { (self.leaves.popup_close)(self.popup.as_ptr()) }
    }
}
impl Clip {
    pub(in crate::app::epub) fn try_new(
        runtime: &'static abi::Runtime,
        leaves: &'static XpEpubLeaves,
        pages: &mut SelectionPages,
        args: XpEpubSelectionArgs,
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
                ptr::addr_of_mut!((*out).leaves).write(leaves);
                ptr::addr_of_mut!((*out).result).write(UnsafeCell::new(None));
                ptr::addr_of_mut!((*out).pages)
                    .write(SelectionPages(pages.0.each_mut().map(Option::take)));
            });
            if child.is_none() {
                (leaves.popup_close)(popup.as_ptr());
            }
            child.map(StableOwner::from)
        }
    }

    #[inline(never)]
    unsafe fn dictionary(&self) -> bool {
        #[cfg(all(target_os = "none", not(feature = "app-test")))]
        {
            // ClipSelectionAccess::Directory checks size and alignment in C++.
            // Its four HalFile handles live only for this registry call.
            let mut context = core::mem::MaybeUninit::<[usize; 64]>::uninit();
            let storage = context.as_mut_ptr().cast();
            let mut registry = core::mem::MaybeUninit::uninit();
            let name = (IO.directory)(storage, registry.as_mut_ptr());
            let found = crate::dictionary::registry::xp_dictionary_registry(
                registry.as_ptr(),
                name,
                CStr::from_ptr(name.cast()).to_bytes().len(),
                false,
            );
            (IO.close)(storage);
            found
        }
        #[cfg(not(all(target_os = "none", not(feature = "app-test"))))]
        false
    }
    #[inline(never)]
    pub(super) unsafe fn enter(&self, parent: &EpubSession) -> bool {
        let hidden = !self.dictionary();
        let font = parent.settings(true).font;
        *self.font.get() = font;
        let frame = &mut *self.frame.get();
        (self.leaves.selection_layout)(&mut frame.layout);
        frame.layout.lookup_hidden = hidden as u8;
        frame.layout.line_height = parent.resources.line_height(font) as i16;
        let words = &mut *self.words.get();
        if !words::extract(parent, &self.pages, &self.args, font, words) || words.is_empty() {
            parent.loop_log_at(1, b"CLIP", &[b"No selectable words on current page"]);
            return false;
        }
        let mut first = -1;
        let mut last = -1;
        if self.args.restore != 0 {
            for (i, w) in words
                .iter()
                .enumerate()
                .take_while(|(_, w)| w.pageOffset == 0)
            {
                if w.pageWordIndex == self.args.anchor {
                    first = i as i32;
                }
                if w.pageWordIndex == self.args.cursor {
                    last = i as i32;
                }
            }
        }
        let mut state = State::init(
            words,
            self.args.mode,
            frame.layout.screen.w.into(),
            first,
            last,
        );
        if self.args.x >= 0 {
            state.range_start = -1;
            let mut event = selection::Input::default();
            event.tap = 1;
            event.input.touch_x = self.args.x as i16;
            event.input.touch_y = self.args.y as i16;
            let effect = state.update(words, &frame.layout, event);
            state.ignore_touch = 1;
            if self.apply(parent, &state, words, effect) {
                return false;
            }
        }
        self.model.with(|m| {
            m.state = state;
            m.touch = frame.layout.touch != 0;
        });
        parent.request_update();
        true
    }

    unsafe fn finish(&self, value: Option<Selection>) -> bool {
        *self.result.get() = Some(ReaderChildResult::Clip(value));
        true
    }
    unsafe fn apply(
        &self,
        parent: &EpubSession,
        state: &State,
        words: &[Word],
        effect: selection::Update,
    ) -> bool {
        if effect.invalidate != 0 {
            parent.request_update();
        }
        match effect.kind {
            selection::CANCEL => self.finish(None),
            selection::CONFIRMED => {
                let (first, last) = state.bounds();
                let span = &words[first..=last];
                #[cfg(all(target_os = "none", not(feature = "app-test")))]
                let low = (IO.low_memory)(span.len());
                #[cfg(not(all(target_os = "none", not(feature = "app-test"))))]
                let low = false;
                if !low {
                    if let Some(selected) = Selection::from_words(
                        span,
                        effect.action,
                        state.selected < state.range_start,
                    ) {
                        return self.finish(Some(selected));
                    }
                }
                #[cfg(all(target_os = "none", not(feature = "app-test")))]
                {
                    use xp_core::i18n::ids::*;
                    let label = |id| parent.resources.translate(id).data;
                    (IO.error)(
                        self.popup.as_ptr(),
                        label(if low {
                            STR_MEMORY_ERROR
                        } else {
                            STR_CLIPPING_TOO_LONG
                        }),
                        label(STR_BACK),
                    );
                }
                parent.request_update();
                false
            }
            _ => false,
        }
    }
    pub(super) unsafe fn active(&self) -> bool {
        (self.leaves.popup_active)(self.popup.as_ptr()) != 0
    }
    unsafe fn buttons(&self, _buttons: u8) {
        #[cfg(all(target_os = "none", not(feature = "app-test")))]
        if (IO.buttons)(self.popup.as_ptr(), _buttons) {
            app::request_update();
        }
    }
    unsafe fn touch(&self, _event: &mut selection::Input, _ignore: bool, _dragging: bool) {
        #[cfg(all(target_os = "none", not(feature = "app-test")))]
        (IO.touch)(_event, _ignore, _dragging);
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
    pub(super) unsafe fn input(&self, parent: &EpubSession, input: Input, home: bool) -> bool {
        if home {
            return self.finish(None);
        }
        if self.model.with(|m| m.gate.needs_input()) {
            if let Some(done) = self.rejected(&input, true) {
                return done;
            }
        }
        let touch = self.model.with(|m| m.touch);
        let runtime = parent.runtime;
        let token = if touch {
            (runtime.render_lock)()
        } else {
            if !self.model.with(|m| m.state.poll(input)) {
                parent.loop_log_at(1, b"CLIP", &[b"Selection button queue full"]);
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
                    parent.request_update();
                }
                if popup.consumed != 0 {
                    break false;
                }
                let mut event = selection::Input {
                    input,
                    ..Default::default()
                };
                self.touch(&mut event, state.ignore_touch != 0, state.dragging != 0);
                (
                    state.update(words, &(*self.frame.get()).layout, event),
                    true,
                )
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
            if self.apply(parent, &state, words, effect) {
                break true;
            }
            if stop {
                break false;
            }
        };
        self.model.with(|m| m.state = state);
        done
    }
    pub(super) unsafe fn exit(&self) {
        #[cfg(all(
            target_os = "none",
            feature = "display-uc8253",
            not(feature = "reader-strips"),
            not(feature = "app-test")
        ))]
        {
            (IO.forget_book)(self.popup.as_ptr());
            (IO.forget)(ptr::addr_of!((*self.frame.get()).commands[17]).cast());
        }
    }
    pub(super) unsafe fn render(&self) -> bool {
        #[cfg(all(target_os = "none", not(feature = "app-test")))]
        selection_render::render(selection_render::Source::Book(ptr::from_ref(self)));
        true
    }
}

#[cfg(all(target_os = "none", not(feature = "app-test")))]
impl Clip {
    pub(super) unsafe fn loan(&self, replay: bool) -> selection_render::Frame {
        let frame = &mut *self.frame.get();
        if !replay {
            frame.rendered = self.model.with(|m| m.state);
            let old = frame.layout;
            (self.leaves.selection_layout)(&mut frame.layout);
            frame.layout.lookup_hidden = old.lookup_hidden;
            frame.layout.line_height = old.line_height;
        }
        let index = if replay {
            frame.painted.page
        } else {
            frame.rendered.page
        };
        let page = self.pages.0[index as usize]
            .as_ref()
            .unwrap()
            .borrow()
            .arena();
        let words = &*self.words.get();
        selection_render::Frame {
            state: &frame.rendered,
            layout: &mut frame.layout,
            words: words.as_ptr(),
            count: words.len() as u32,
            bytes: page.as_ptr(),
            len: page.len(),
            font: *self.font.get(),
            left: self.args.left,
            top: self.args.top,
            painted: &mut frame.painted,
            next: &mut frame.next,
            commands: frame.commands.as_mut_ptr(),
        }
    }
    pub(super) unsafe fn dialog(&self) -> *mut c_void {
        if !self.active() {
            return ptr::null_mut();
        }
        (*self.frame.get()).painted.valid = 0;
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
            (*self.frame.get()).painted.valid = 0;
        });
    }
    #[cfg(all(feature = "display-uc8253", not(feature = "reader-strips")))]
    pub(super) unsafe fn storage(&self) -> *const c_void {
        ptr::addr_of!((*self.frame.get()).commands[17]).cast()
    }
}
