#![allow(unsafe_code)]
//! Loop-owned editing and child delivery. A visit mutex protects rows through
//! publication and is released before the panel transfer. RenderLock protects
//! the replay arena and popup lifetime. Only publication uses ModelCell.
use super::{
    editor::{Editor, Effect},
    *,
};
use crate::app::{
    app, epub::manual_sync::XP_READER_SYNC, settings::NativeMemory, ActivityResult, App, ModelCell,
    Owner, Session, Transition,
};
use crate::settings::{
    opds::device::{self as servers, with_store},
    save,
};
use core::{
    cell::UnsafeCell,
    ffi::{c_void, CStr},
    ptr,
};
use xp_core::i18n::ids::*;
use xp_ui::{model::Input, runtime::SceneGate, settings::root::Commands};
mod paint;
type Raw = *mut c_void;
const FORMATS: [u16; 4] = [
    STR_FMT_AUTHOR_TITLE,
    STR_FMT_TITLE_AUTHOR,
    STR_FMT_TITLE,
    STR_FMT_SERVER_FILENAME,
];

enum Failure {
    None,
    Enter,
    Action,
}
struct Publication {
    state: State,
    hits: Hits,
    ready: bool,
    failure: Failure,
    gate: SceneGate,
}
struct Screen {
    app: &'static App,
    model: ModelCell<Publication>,
    popup: Raw,
    mutex: UnsafeCell<core::mem::MaybeUninit<[usize; 8]>>,
    editor: UnsafeCell<Editor>,
    frame: UnsafeCell<paint::Frame>,
    commands: UnsafeCell<Commands<NativeMemory>>,
}

#[inline(never)]
pub(in crate::app) fn create(picker: bool, edit: Option<i32>) -> Option<Owner> {
    let app = app()?;
    unsafe {
        let popup = if edit.is_none() {
            (app.epub.popup_open)()
        } else {
            ptr::null_mut()
        };
        if edit.is_none() && popup.is_null() {
            return None;
        }
        let owner = Owner::session(|p: *mut Screen| {
            (&raw mut (*p).app).write(app);
            (&raw mut (*p).popup).write(popup);
            servers::xp_servers_init_visit((&raw mut (*p).mutex).cast());
            (&raw mut (*p).editor).write(UnsafeCell::new(Editor::default()));
            (&raw mut (*p).commands).write(UnsafeCell::new(Commands::new()));
            (&raw mut (*p).model).write(ModelCell::new(
                Publication {
                    state: State::new(
                        if edit.is_some() { EDITOR } else { SERVERS },
                        edit.unwrap_or(-1),
                        picker as u8,
                    ),
                    hits: Hits::default(),
                    ready: false,
                    failure: Failure::None,
                    gate: SceneGate::default(),
                },
                app.runtime,
            ));
            paint::Frame::init((&raw mut (*p).frame).cast());
        });
        if owner.is_none() && !popup.is_null() {
            (app.epub.popup_close)(popup)
        }
        owner
    }
}
pub(in crate::app) fn push_settings(app: &App) -> bool {
    push(app, create(false, None))
}
fn push(app: &App, owner: Option<Owner>) -> bool {
    let Some(owner) = owner else { return false };
    app.input.borrow_mut().reset();
    app.navigation.queue(Transition::Push(owner));
    true
}
impl Drop for Screen {
    fn drop(&mut self) {
        unsafe { servers::xp_servers_destroy_visit(self.mutex.get().cast()) }
        if !self.popup.is_null() {
            unsafe { (self.app.epub.popup_close)(self.popup) }
        }
    }
}
struct Visit<'a>(&'a Screen);
impl Drop for Visit<'_> {
    fn drop(&mut self) {
        unsafe { self.0.release() }
    }
}
impl Screen {
    fn lock(&self) -> Visit<'_> {
        unsafe { servers::xp_servers_lock_visit(self.mutex.get().cast(), true) }
        Visit(self)
    }
    unsafe fn release(&self) {
        servers::xp_servers_lock_visit(self.mutex.get().cast(), false);
    }
    fn raw(&self) -> Raw {
        ptr::from_ref(self).cast_mut().cast()
    }
    fn back(&self) {
        if self.model.with(|m| m.state.picker != 0) {
            if !self.app.go_home(3, false) {
                self.failed_push();
            }
        } else {
            self.app.input.borrow_mut().reset();
            self.app.navigation.queue(Transition::Pop);
        }
    }
    fn log(&self, entering: bool) {
        let message: &[u8] = match (self.popup.is_null(), entering) {
            (false, true) => b"Entering activity: OpdsServerList",
            (false, false) => b"Exiting activity: OpdsServerList",
            (true, true) => b"Entering activity: OpdsSettings",
            (true, false) => b"Exiting activity: OpdsSettings",
        };
        unsafe {
            self.app.epub.log_line(
                0,
                abi::Text::from_bytes(b"ACT"),
                abi::Text::from_bytes(message),
            )
        }
    }
    fn count(s: &State, servers: u16) -> u16 {
        if s.kind == EDITOR {
            7 - u16::from(s.new_server)
        } else {
            servers + if s.picker != 0 { 1 } else { 3 }
        }
    }
    fn reload(&self, event: u8) {
        let action = self.model.with(|m| m.state.selection(event, 0).0);
        let refused = servers::reload().is_err();
        self.model.with(|m| {
            if refused {
                m.failure = Failure::Action;
            }
            if action == SelectionAction::ReloadAndReset {
                m.state.select(0, true)
            }
            m.ready = false;
        });
        if refused {
            self.app.request(false);
        }
    }
    #[inline(never)]
    fn edit(&self, result: Option<&[u8]>, delete: bool) {
        let effect = {
            let _guard = self.lock();
            let mut state = self.model.with(|m| m.state);
            let editor = unsafe { &mut *self.editor.get() };
            let effect = with_store(|store| {
                if delete {
                    editor.delete(&mut state, store)
                } else {
                    editor.returned(&mut state, store, result)
                }
            });
            self.model.with(|m| m.state = state);
            effect
        };
        if effect == Effect::MemoryError {
            return self.failed_push();
        }
        if effect == Effect::Finish {
            self.back()
        }
        if effect == Effect::SaveError {
            let index = self.model.with(|m| m.state.server_index);
            servers::xp_servers_failed(index, delete);
            self.app.request(false)
        }
        if !delete && result.is_some() {
            self.app.request(false)
        }
    }
    #[inline(never)]
    fn activate(&self, index: i32) {
        let count = servers::xp_servers_count() as i32;
        let (action, value) = self.model.with(|m| {
            m.failure = Failure::None;
            m.state.select(index, false);
            m.state.selection(SERVER_ACTIVATE, count)
        });
        if self.popup.is_null() {
            if index == 6 {
                self.edit(None, true)
            } else {
                unsafe {
                    if !(&*self.editor.get()).push(self.app, index as usize) {
                        self.failed_push();
                    }
                }
            }
            return;
        }
        match action {
            SelectionAction::Browse => {
                let launch = abi::Launch::new(abi::OPDS, abi::LaunchPayload::Opds(value as u32));
                if !self.app.navigate(launch) {
                    self.failed_push();
                }
            }
            SelectionAction::Edit | SelectionAction::AddFromPicker => {
                if !push(self.app, create(false, Some(value))) {
                    self.failed_push();
                }
            }
            SelectionAction::Folder => unsafe {
                let launch = keyboard::Launch {
                    title: self.app.resources.translate(STR_OPDS_DOWNLOAD_FOLDER),
                    initial: abi::Text::from_terminated(
                        CStr::from_ptr(servers::xp_servers_folder().cast()).to_bytes_with_nul(),
                    ),
                    maximum: 63,
                    input_type: 0,
                };
                if !keyboard::launch(&launch) {
                    self.failed_push();
                }
            },
            SelectionAction::Format => unsafe {
                (self.app.epub.popup_show)(
                    self.popup,
                    self.app.resources.translate(STR_OPDS_FILENAME_FORMAT),
                    abi::Text::from_bytes(b""),
                    4,
                    (*servers::xp_servers_format()).into(),
                    label,
                    self.raw(),
                    choose,
                    self.raw(),
                );
                self.app.request(false);
            },
            _ => {}
        }
        self.app.request(false)
    }
}
unsafe extern "C" fn label(raw: Raw, i: u32, sink: abi::TextSink, ctx: Raw) -> u8 {
    let Some(&id) = FORMATS.get(i as usize) else {
        return 0;
    };
    sink(ctx, (*raw.cast::<Screen>()).app.resources.translate(id))
}
unsafe extern "C" fn choose(raw: Raw, i: i32) {
    if (0..4).contains(&i) {
        {
            let _guard = (*raw.cast::<Screen>()).lock();
            *servers::xp_servers_format() = i as u8;
        }
        save::save();
    }
}
impl Session for Screen {
    fn facts(&self) -> abi::LegacyFacts {
        abi::LegacyFacts {
            kind: u8::MAX,
            reader: 0,
            remote_input: 0,
            prevent_sleep: 0,
            exclusive_storage: 0,
            skip_delay: 0,
            input_over_page: 0,
        }
    }
    fn enter(&self, _: &App) {
        self.log(true);
        {
            let _guard = self.lock();
            if !unsafe { (*self.commands.get()).reserve(32) } {
                self.model.with(|m| m.failure = Failure::Enter);
                drop(_guard);
                return self.back();
            }
            if self.popup.is_null() {
                let mut state = self.model.with(|m| m.state);
                let editor = unsafe { &mut *self.editor.get() };
                let Some(()) = with_store(|s| editor.load(&mut state, &s.vector)) else {
                    self.model.with(|m| m.failure = Failure::Enter);
                    drop(_guard);
                    return self.back();
                };
                self.model.with(|m| m.state = state);
            }
            self.app.request(false);
            if !self.popup.is_null() {
                self.reload(SERVER_ENTER)
            }
        }
    }
    fn input(&self, app: &App, input: Input) {
        if !self.popup.is_null() {
            let response = unsafe {
                app.epub
                    .popup_input(ptr::NonNull::new_unchecked(self.popup))
            };
            if response.changed != 0 {
                app.request(false)
            }
            if response.consumed != 0 {
                return;
            }
        }
        let servers = servers::xp_servers_count() as u16;
        let (retry, effect) = self.model.with(|m| {
            let a = m.gate.input(&input);
            let event = if m.gate.failed() {
                driver::Event::Rejected(input)
            } else if a.consume || !m.state.interest(input.now_ms).due(&input) {
                return (a.retry, None);
            } else {
                driver::Event::Frame(input)
            };
            let facts = driver::Facts {
                count: Self::count(&m.state, servers),
                ..Default::default()
            };
            (
                a.retry,
                Some(driver::update(
                    &mut m.state,
                    &m.gate,
                    m.ready.then_some(&m.hits),
                    event,
                    facts,
                )),
            )
        });
        if retry {
            app.request(false)
        }
        let Some(e) = effect else { return };
        if e.invalidate {
            app.request(false)
        }
        if e.feedback == driver::Feedback::Tap {
            unsafe { (app.runtime.touch_feedback)(0) }
        }
        match e.action {
            driver::Action::Back => self.back(),
            driver::Action::Activate => self.activate(e.value),
            _ => {}
        }
    }
    fn render(&self, _: &mut abi::RenderToken) -> bool {
        self.draw()
    }
    fn exit(&self) {
        unsafe { (XP_READER_SYNC.forget)(self.raw()) }
        self.log(false)
    }
    fn take_result(&self) -> ActivityResult {
        if self.model.with(|m| matches!(m.failure, Failure::Enter)) {
            ActivityResult::Dialog(None)
        } else {
            ActivityResult::Closed
        }
    }
    fn returned(&self, app: &App, result: ActivityResult) {
        match result {
            ActivityResult::Dialog(None) => self.failed_push(),
            ActivityResult::Closed => {
                let _guard = self.lock();
                self.reload(SERVER_EDITOR_RETURN)
            }
            ActivityResult::Keyboard(r) => {
                let text = r.as_ref().and_then(keyboard::Result::text);
                if self.popup.is_null() {
                    self.edit(text, false)
                } else if let Some(text) = text {
                    {
                        let _guard = self.lock();
                        editor::folder(text, unsafe { &mut *servers::xp_servers_folder() });
                    }
                    save::save();
                    app.request(false)
                }
            }
            _ => {}
        }
    }
    fn failed_push(&self) {
        unsafe { (&*self.editor.get()).failed_push() }
        self.model.with(|m| m.failure = Failure::Action);
        self.app.request(false);
    }
}

#[cfg(all(feature = "serial-control", not(feature = "app-test")))]
impl crate::app::ControlScreen for Screen {
    fn control_screen(&self) -> crate::app::session_name::Screen {
        crate::app::session_name::Screen::Opds {
            editor: self.popup.is_null(),
        }
    }
}
