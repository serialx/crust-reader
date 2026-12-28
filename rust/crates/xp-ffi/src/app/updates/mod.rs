//! The loop owns child results, service calls and navigation. RenderLock keeps
//! the native canvas alive. Its recursive resource lock precedes the model lock.
mod bank;
mod buffers;
mod catalogue;
mod content;
use catalogue::Catalogue;
use content::Content;
mod flow;
mod fonts;
mod jobs;
mod labels;
mod manifest;
mod model;
mod paint;
use super::{
    abi, app, dialog, files, resources::Text, settings, ActivityResult, App, ModelCell, Owner,
    Session, Transition,
};
use core::{
    cell::Cell,
    ffi::{c_char, c_void, CStr},
    mem::{self, MaybeUninit},
    ptr,
};
use model::Model;
use xp_core::i18n::ids::*;
use xp_ui::{
    model::{Input, BACK, TOUCH_RELEASED},
    runtime::SceneGate,
    settings::root::Host,
    updates::{state::*, Feedback},
};
type Raw = *mut c_void;
extern "C" {
    fn xp_update_canvas(name: *const c_char, bytes: usize) -> Raw;
    fn xp_update_release(c: Raw, finalize: bool);
    fn xp_update_lock(c: Raw);
    fn xp_update_unlock(c: Raw);
    fn xp_update_detach(c: Raw);
}
unsafe extern "C" {
    safe fn xp_update_station();
    safe fn xp_update_restart();
}
struct Lock(Raw);
impl Drop for Lock {
    fn drop(&mut self) {
        unsafe { xp_update_unlock(self.0) }
    }
}
pub(super) struct Screen {
    catalog: core::cell::UnsafeCell<manifest::Catalog>,
    pub(super) cancel: Cell<bool>,
    app: &'static App,
    kind: Kind,
    canvas: Raw,
    model: ModelCell<Model>,
    path: Cell<Option<Text>>,
    // Zero on entry. The kind never changes: SD image size on Sd,
    // last progress paint time in milliseconds on Fonts.
    size: Cell<u32>,
    suspended: Cell<bool>,
    #[cfg(feature = "ui-oracle")]
    fixture: bool,
}
fn name(kind: Kind) -> &'static CStr {
    match kind {
        Kind::Ota => c"OtaUpdate",
        Kind::Sd => c"SdFirmwareUpdate",
        Kind::Cache => c"ClearCache",
        Kind::Fonts => c"FontDownload",
    }
}
#[derive(Clone, Copy)]
pub(super) enum Launch {
    Cache,
    Ota,
    Fonts,
    Sd { recovery: bool },
}
pub(super) fn create(app: &'static App, launch: Launch) -> Option<Owner> {
    let kind = match launch {
        Launch::Cache => Kind::Cache,
        Launch::Ota => Kind::Ota,
        Launch::Fonts => Kind::Fonts,
        Launch::Sd { .. } => Kind::Sd,
    };
    make(
        app,
        kind,
        matches!(launch, Launch::Sd { recovery: true }),
        None,
    )
}
#[inline(never)]
fn make(app: &'static App, kind: Kind, recovery: bool, fixture: Option<u8>) -> Option<Owner> {
    let host = settings::NativeHost { app };

    unsafe {
        let canvas = xp_update_canvas(name(kind).as_ptr(), mem::size_of::<Content>());
        if canvas.is_null() {
            return None;
        }
        // The native canvas reserves its aligned prefix until release.
        canvas.cast::<Content>().write(Content::new(
            labels::IDS.map(|id| host.translate(id).as_ptr()),
        ));
        let mut state = State::new(kind as u8, recovery.into());
        if let Some(phase) = fixture {
            state.phase = phase;
            state.processed = 49;
            state.total = 100;
            if kind == Kind::Fonts {
                state.has_groups = 1;
                state.file_count = 2
            }
            if kind == Kind::Ota && phase == 2 {
                state.popup_active = 1;
                state.popup_selected = 1
            }
            #[cfg(feature = "ui-oracle")]
            {
                extern "C" {
                    fn xp_update_fixture_data(c: Raw, kind: u8, phase: u8) -> bool;
                }
                if !xp_update_fixture_data(canvas, kind as u8, phase)
                    || !(*canvas.cast::<Content>()).fixture(
                        kind,
                        phase,
                        host.translate(STR_FIRMWARE_WRONG_DEVICE),
                    )
                {
                    xp_update_release(canvas, false);
                    ptr::drop_in_place(canvas.cast::<Content>());
                    xp_update_release(canvas, true);
                    return None;
                }
            }
        }
        let owner = Owner::session(|p: *mut Screen| {
            (&raw mut (*p).app).write(app);
            (&raw mut (*p).catalog)
                .write(core::cell::UnsafeCell::new(manifest::Catalog::default()));
            (&raw mut (*p).cancel).write(Cell::new(false));
            (&raw mut (*p).kind).write(kind);
            (&raw mut (*p).canvas).write(canvas);
            (&raw mut (*p).path).write(Cell::new(None));
            (&raw mut (*p).size).write(Cell::new(0));
            (&raw mut (*p).suspended).write(Cell::new(false));
            #[cfg(feature = "ui-oracle")]
            (&raw mut (*p).fixture).write(fixture.is_some());
            ModelCell::initialize(&raw mut (*p).model, app.runtime, |m| {
                m.write_bytes(0, 1);
                (*m).state = state;
            });
        });
        if owner.is_none() {
            xp_update_release(canvas, false);
            ptr::drop_in_place(canvas.cast::<Content>());
            xp_update_release(canvas, true)
        }
        owner
    }
}
#[no_mangle]
pub extern "C" fn xp_app_sd_recovery() {
    let a = app().unwrap();
    a.replace(create(a, Launch::Sd { recovery: true }).unwrap_or_else(|| crate::abort()))
}
#[cfg(feature = "ui-oracle")]
#[no_mangle]
pub extern "C" fn xp_app_update_fixture(raw: u8, phase: u8) {
    let kind = match raw {
        0 => Kind::Ota,
        1 => Kind::Sd,
        2 => Kind::Fonts,
        3 => Kind::Cache,
        _ => return,
    };
    let a = app().unwrap();
    if let Some(owner) = make(a, kind, kind == Kind::Sd && phase == 0, Some(phase)) {
        a.replace(owner)
    }
}
impl Drop for Screen {
    fn drop(&mut self) {
        unsafe {
            xp_update_release(self.canvas, false);
            ptr::drop_in_place(self.canvas.cast::<Content>());
            xp_update_release(self.canvas, true)
        }
    }
}
impl Screen {
    fn lock(&self) -> Lock {
        unsafe { xp_update_lock(self.canvas) }
        Lock(self.canvas)
    }
    fn request(&self, now: bool) {
        self.app.request(now)
    }
    fn wait(&self) {
        unsafe { (self.app.epub.child_selection_physical.wait_paint)() }
    }
    fn haptic(&self) {
        unsafe { (self.app.runtime.touch_feedback)(0) }
    }
    fn finish(&self) {
        self.app.input.borrow_mut().reset();
        self.app.navigation.queue(Transition::Pop);
    }
    fn push(&self, child: Option<Owner>) {
        let Some(child) = child else {
            return self.finish();
        };
        self.app.input.borrow_mut().reset();
        self.app.navigation.queue(Transition::Push(child));
    }
    fn picker(&self) {
        self.push(files::device::create(files::Launch::PickFirmware))
    }
    fn wifi(&self) {
        self.push(super::wifi::sync_child())
    }
    fn station(&self) {
        xp_update_station()
    }
    fn delay(&self, ms: u32) {
        unsafe { (self.app.runtime.delay_ms)(ms) }
    }
    fn restart(&self) {
        xp_update_restart()
    }
    fn disconnect(&self) -> bool {
        settings::section::disconnect_update()
    }
    fn silent_restart(&self) {
        unsafe {
            if (super::epub::manual_sync::XP_READER_SYNC.prepare_home)() {
                let r = self.app.resources;
                r.popup_draw(r.translate(STR_LOADING_POPUP));
                (self.app.epub.restart_reader)(super::epub::abi::RestartPhase::Finish as u8);
            }
        }
    }
    fn translate(&self, id: u16) -> &'static CStr {
        settings::NativeHost { app: self.app }.translate(id)
    }
    fn error(&self, id: Option<u16>) {
        let _guard = self.lock();
        self.set_error(id.map_or(c"", |n| self.translate(n)), c"");
    }
    fn set_error(&self, msg: &CStr, detail: &CStr) {
        // Caller holds the render or canvas guard.
        unsafe {
            (*self.canvas.cast::<Content>())
                .view
                .error
                .assign(msg, detail)
        }
    }
    fn confirm(&self, id: u16, name: &[u8]) {
        unsafe {
            let launch = dialog::Launch {
                heading: self.app.resources.translate_terminated(id).text(),
                body: abi::Text::from_bytes(name),
                ..mem::zeroed()
            };
            if !matches!(dialog::xp_app_dialog_push(&launch), dialog::Push::Pending) {
                self.request(false)
            }
        }
    }
    fn log(&self, enter: bool) {
        let msg: &[u8] = match (self.kind, enter) {
            (Kind::Ota, true) => b"Entering activity: OtaUpdate",
            (Kind::Ota, false) => b"Exiting activity: OtaUpdate",
            (Kind::Sd, true) => b"Entering activity: SdFirmwareUpdate",
            (Kind::Sd, false) => b"Exiting activity: SdFirmwareUpdate",
            (Kind::Fonts, true) => b"Entering activity: FontDownload",
            (Kind::Fonts, false) => b"Exiting activity: FontDownload",
            (Kind::Cache, true) => b"Entering activity: ClearCache",
            (Kind::Cache, false) => b"Exiting activity: ClearCache",
        };
        unsafe {
            self.app
                .epub
                .log_line(0, abi::Text::from_bytes(b"ACT"), abi::Text::from_bytes(msg))
        }
    }
}
impl Session for Screen {
    fn facts(&self) -> abi::LegacyFacts {
        self.model.with(|m| abi::LegacyFacts {
            kind: u8::MAX,
            skip_delay: m.state.delay().into(),
            prevent_sleep: m.state.sleep().into(),
            reader: 0,
            remote_input: 0,
            exclusive_storage: 0,
            input_over_page: 0,
        })
    }
    fn enter(&self, _: &App) {
        self.log(true);
        #[cfg(feature = "ui-oracle")]
        if self.fixture {
            if self.kind == Kind::Fonts {
                self.log(true)
            }
            return self.request(false);
        }
        self.start()
    }
    #[inline(never)]
    fn input(&self, _: &App, _: Input) {
        #[cfg(feature = "ui-oracle")]
        if self.fixture {
            return;
        }
        let (rows, families) = {
            let _guard = self.lock();
            let c = self.catalogue();
            (
                c.rows(self.model.with(|m| m.state.phase)),
                c.families.len() as i32,
            )
        };
        let mut input = Input::default();
        unsafe { self.app.epub.input_snapshot(&mut input) }
        self.dispatch(input, rows, families)
    }
    fn render(&self, _: &mut abi::RenderToken) -> bool {
        unsafe { self.draw() };
        true
    }
    fn exit(&self) {
        unsafe { xp_update_detach(self.canvas) }
        self.model.with(|m| m.ready = false);
        self.log(false);
        #[cfg(feature = "ui-oracle")]
        if self.fixture {
            return;
        }
        self.leave()
    }
    fn take_result(&self) -> ActivityResult {
        ActivityResult::Closed
    }
    fn returned(&self, _: &App, r: ActivityResult) {
        match r {
            ActivityResult::SyncWifi(cancelled) => self.joined(!cancelled),
            ActivityResult::Firmware(path) => self.picked(path),
            ActivityResult::Dialog(result) => {
                let cancelled = !matches!(result, Some(dialog::Result::Confirmed(_)));
                if self.kind == Kind::Sd {
                    self.confirmed(cancelled)
                } else {
                    self.delete(cancelled)
                }
            }
            _ => {}
        }
    }
    fn failed_push(&self) {
        self.request(false)
    }
}
#[cfg(feature = "serial-control")]
impl super::ControlScreen for Screen {
    fn control_screen(&self) -> super::session_name::Screen {
        super::session_name::Screen::Update(name(self.kind))
    }
}

#[cfg(target_pointer_width = "32")]
const _: () = assert!(mem::size_of::<Content>() <= 536 && mem::align_of::<Content>() <= 4);
