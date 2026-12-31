//! The loop task advances a private state copy. The render task borrows only
//! the published snapshot and owns the command buffer under the render lock.
use super::{
    abi, app, scene, ActivityResult, App, ModelCell, Owner, Services, Session, Transition,
};
use core::{cell::UnsafeCell, ffi::c_void, ptr};
use xp_ui::{
    ffi::Paint,
    model::Input,
    network::{
        usb::{Call, Leaves, State},
        usb_view as view,
    },
    runtime::{Publication, SceneGate},
    scene::{Arena, Command, Rect, Refresh},
};

unsafe extern "C" {
    fn xp_usb_begin() -> bool;
    fn xp_usb_end();
    fn xp_usb_state() -> u8;
    fn xp_usb_suspended() -> bool;
    fn xp_usb_disconnect() -> bool;
    fn xp_usb_prepare_restart() -> bool;
    fn xp_usb_finish_restart();
    #[cfg(feature = "app-test")]
    fn xp_usb_release_fonts();
    #[cfg(feature = "app-test")]
    fn xp_usb_restore_fonts();
    #[cfg(not(feature = "app-test"))]
    fn xp_web_font_released();
    fn xp_usb_layout(out: *mut view::Layout);
    fn xp_usb_height(
        context: *mut c_void,
        handle: u32,
        font: i32,
        width: i16,
        bold: u8,
        lines: u8,
    ) -> i16;
    fn xp_usb_draw(
        context: *mut c_void,
        target: *const xp_core::glyph::GlyphTarget,
        command: *const Command,
        clip: Rect,
    );
}

#[derive(Clone, Copy, PartialEq)]
#[repr(u8)]
enum Preparing {
    Pending,
    Displayed,
    Rejected,
}

struct Model {
    state: State,
    preparing: Preparing,
    gate: SceneGate,
}
struct Drive {
    app: &'static App,
    model: ModelCell<Model>,
    commands: UnsafeCell<[Command; 6]>,
}

pub(super) fn create() -> Option<Owner> {
    let app = app()?;
    // Initialize the fixed arena in place, before publishing the owner.
    unsafe {
        Owner::session(|p: *mut Drive| {
            ptr::addr_of_mut!((*p).app).write(app);
            ptr::addr_of_mut!((*p).model).write(ModelCell::new(
                Model {
                    state: State {
                        preparing: 1,
                        ..State::default()
                    },
                    preparing: Preparing::Pending,
                    gate: SceneGate::default(),
                },
                app.runtime,
            ));
            ptr::addr_of_mut!((*p).commands).write_bytes(0, 1);
        })
    }
}

impl Leaves for &Drive {
    fn publish(&mut self, state: &State) {
        self.model.with(|m| m.state = *state);
    }
    fn call(&mut self, operation: Call, value: u32) -> u32 {
        let app = self.app;
        // No model lock spans a platform call, a render wait or navigation.
        unsafe {
            match operation {
                Call::Now => return (app.runtime.now_ms)(),
                Call::Delay => (app.runtime.delay_ms)(value),
                Call::Diagnostic => self.diagnostic(value),
                Call::Paint => app.request(false),
                Call::PaintWait => {
                    (app.epub.child_selection_physical.wait_paint)();
                    return self
                        .model
                        .with(|m| (m.preparing == Preparing::Displayed).into());
                }
                Call::PreparingStatus => {
                    return self.model.with(|m| {
                        let status = m.preparing;
                        if status == Preparing::Rejected {
                            m.preparing = Preparing::Pending;
                        }
                        status as u32
                    })
                }
                Call::CancelPreparing => {
                    app.input.borrow_mut().reset();
                    app.navigation.queue(Transition::Pop);
                }
                Call::Begin => return xp_usb_begin().into(),
                Call::End => xp_usb_end(),
                Call::State => return xp_usb_state().into(),
                Call::Suspended => return xp_usb_suspended().into(),
                Call::Disconnect => return xp_usb_disconnect().into(),
                // False: sleep has superseded the restart.
                Call::Restart => {
                    if xp_usb_prepare_restart() {
                        let r = app.resources;
                        r.popup_draw(r.translate(xp_core::i18n::ids::STR_LOADING_POPUP));
                        xp_usb_finish_restart();
                    }
                }
            }
        }
        0
    }
}

impl Drive {
    fn run(&self, event: u8, input: Input) {
        let mut state = self.model.with(|m| m.state);
        let mut leaves = self;
        state.run(&mut leaves, event, input, false);
    }
    #[cfg_attr(not(xp_log_level = "2"), inline(always))]
    fn log(&self, level: u8, tag: &[u8], message: &[u8]) {
        unsafe {
            self.app.epub.log_line(
                level,
                abi::Text::from_bytes(tag),
                abi::Text::from_bytes(message),
            )
        }
    }
    fn diagnostic(&self, value: u32) {
        use xp_ui::network::usb::Diagnostic::*;
        let (level, message): (_, &[u8]) = match value {
            n if n == StartFailure as u32 => (1, b"Unable to start USB Drive"),
            n if n == SuspendTimeout as u32 => {
                (2, b"USB Drive host suspend timed out; ending session")
            }
            n if n == WaitTimeout as u32 => (2, b"USB Drive host wait timed out"),
            n if n == StartTimeout as u32 => (2, b"USB Drive startup failure timed out"),
            n if n == IoFailure as u32 => (1, b"USB Drive I/O error; disconnecting host"),
            n if n == DisconnectFailure as u32 => {
                (1, b"Unable to request USB Drive host disconnect")
            }
            n if n == DisconnectTimeout as u32 => {
                (1, b"USB Drive host disconnect timed out; forcing restart")
            }
            _ => return,
        };
        self.log(level, b"USB", message);
    }
    fn paint(&self, state: &State) -> Result<(), &'static [u8]> {
        const BUILD_ERROR: &[u8] = b"Cannot build scene in UsbDrive";
        extern "C" fn valid(_: *mut c_void, handle: u32, generation: u32) -> u8 {
            (generation == 1
                && matches!(
                    handle,
                    view::HEADER | view::FOOTER | view::PREPARING..=view::ERROR
                ))
            .into()
        }
        // The USB scene has no clip scopes. Its header inherits the current renderer clip.
        unsafe extern "C" fn draw(
            context: *mut c_void,
            target: *const xp_core::glyph::GlyphTarget,
            command: *const Command,
            clip: Rect,
        ) {
            if (*command).resource != view::HEADER {
                return xp_usb_draw(context, target, command, clip);
            }
            let Some(app) = app() else { return };
            let resources = app.resources;
            let title = resources.translate(xp_core::i18n::ids::STR_USB_DRIVE);
            #[cfg(not(feature = "app-test"))]
            super::header::reader((*command).rect, title, false);
            #[cfg(feature = "app-test")]
            (resources.header_draw)(
                (*command).rect,
                title,
                abi::Text {
                    data: ptr::null(),
                    len: 0,
                },
                1,
            );
        }
        let mut layout = view::Layout::default();
        // Only the render task uses this arena. No leaf retains a borrowed command.
        let commands = unsafe {
            xp_usb_layout(&mut layout);
            &mut *self.commands.get()
        };
        let mut arena = Arena::new(commands, &mut [], &mut []).map_err(|_| BUILD_ERROR)?;
        let texts = view::TextServices {
            context: ptr::null_mut(),
            height: Some(xp_usb_height),
        };
        view::view(&mut arena, state, &layout, &texts).map_err(|_| BUILD_ERROR)?;
        let scene = arena.finish(Refresh::Fast, 1).map_err(|_| BUILD_ERROR)?;
        let paint = Paint {
            context: ptr::null_mut(),
            clear: None,
            text: None,
            resource_valid: Some(valid),
            resource: Some(draw),
        };
        unsafe {
            scene::present(
                self.app.resources,
                scene::SimpleScreen::Transfer,
                ptr::null(),
                &scene,
                &paint,
                Refresh::Fast,
            )
            .ok_or(b"Invalid scene in UsbDrive".as_slice())?;
        }
        Ok(())
    }
}

impl Session for Drive {
    fn facts(&self) -> abi::LegacyFacts {
        let s = self.model.with(|m| m.state);
        abi::LegacyFacts {
            kind: abi::USB_DRIVE,
            prevent_sleep: s.prevent_sleep().into(),
            exclusive_storage: (s.preparing == 0 || s.restart_requested == 0).into(),
            reader: 0,
            remote_input: 0,
            skip_delay: 0,
            input_over_page: 0,
        }
    }
    fn enter(&self, app: &App) {
        self.log(0, b"ACT", b"Entering activity: UsbDrive");
        {
            let _lock = app.render_lock();
            unsafe {
                #[cfg(feature = "app-test")]
                xp_usb_release_fonts();
                #[cfg(not(feature = "app-test"))]
                {
                    crate::font_sd::catalog::xp_sd_release_for_storage(
                        app.resources.font_owner.get().cast(),
                    );
                    xp_web_font_released();
                }
            }
        }
        self.run(0, Input::default());
    }
    fn input(&self, app: &App, input: Input) {
        if self
            .model
            .with(|m| m.gate.needs_input() && m.gate.input(&input).retry)
        {
            app.request(false);
        }
        // Rejection must never stall cancellation, disconnect or timeout handling.
        self.run(2, input);
    }
    fn render(&self, _: &mut abi::RenderToken) -> bool {
        let state = self.model.with(|m| m.state);
        if let Err(message) = self.paint(&state) {
            self.model.with(|m| {
                m.gate.reject();
                m.preparing = Preparing::Rejected;
            });
            self.log(1, b"RUI", message);
            // Legacy rendering records the visit even on rejection. Only the
            // preparing latch, set below after refresh, authorizes handoff.
            return true;
        }
        let current = |s: &State| {
            s.preparing == state.preparing
                && s.phase == state.phase
                && s.restart_requested == state.restart_requested
        };
        if self.model.with(|m| m.gate.publish(current(&m.state))) == Publication::Stale {
            self.app.request(false);
        }
        unsafe { (self.app.resources.refresh)(Refresh::Fast as u8) };
        self.model.with(|m| {
            if current(&m.state) && state.preparing != 0 && m.preparing != Preparing::Rejected {
                m.preparing = Preparing::Displayed;
            }
        });
        true
    }
    fn exit(&self) {
        self.run(1, Input::default());
        self.log(0, b"ACT", b"Exiting activity: UsbDrive");
        if self
            .model
            .with(|m| m.state.preparing != 0 || m.state.start_failed != 0)
        {
            unsafe {
                #[cfg(feature = "app-test")]
                xp_usb_restore_fonts();
                #[cfg(not(feature = "app-test"))]
                super::settings::section::restore_ui_font(self.app);
            }
        }
    }
    fn take_result(&self) -> ActivityResult {
        ActivityResult::Closed
    }
    fn returned(&self, _: &App, _: ActivityResult) {}
    fn failed_push(&self) {}
}
#[cfg(all(feature = "serial-control", not(feature = "app-test")))]
impl super::ControlScreen for Drive {
    fn control_screen(&self) -> super::session_name::Screen {
        super::session_name::Screen::Usb
    }
}

// Historical effect records start mid-session, including wrapped timers.
#[cfg(feature = "app-test")]
#[path = "../../../../../test/ui_network/usb_effects.rs"]
mod effects;
