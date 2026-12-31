//! The App token protects row replacement, child effects and source lifetime.
//! Input and rendering share only the short publication critical section.
use super::*;
use crate::app::{self as application, row_presenter, stable_owner::StableOwner, Transition};
use core::{cell::UnsafeCell, ffi::c_void, ptr};
use presentation::{Action, Chrome, Loan};
use xp_ui::home::file_view::{self, Layout};
mod card;
pub(in crate::app) fn cache_path(path: &[u8]) -> Option<Text> {
    (&Card::default()).cache_path(path)
}
mod paint;
pub(in crate::app) use card::Card;
pub(in crate::app) use paint::Display;

#[cfg(not(feature = "band-only"))]
use application::library_list::session::browser_widget::numbered_icon;
use application::library_list::session::{browser_rows, browser_widget::Widget};

fn app() -> &'static App {
    // The App owns every Screen and outlives all presentation loans.
    application::app().unwrap_or_else(|| crate::abort())
}

type Visit = Session<u32>;
type Publication = Model<State, hits::Layout, u32>;
type Locked<'a> = browser_rows::Locked<'a, State>;

struct Screen {
    // Drop the callback before its selection cell and visit.
    widget: Widget,
    visit: StableOwner<Visit>,
    result: core::cell::Cell<Option<Text>>,
    chosen: core::cell::Cell<i32>,
    display: Display,
}

pub(in crate::app) fn create(launch: Launch<'_>) -> Option<Owner> {
    Visit::launch(launch, |visit| unsafe {
        Owner::session(|out: *mut Screen| {
            (&raw mut (*out).visit).write(visit.into());
            (&raw mut (*out).result).write(Default::default());
            (&raw mut (*out).chosen).write(core::cell::Cell::new(-1));
            Widget::init(&raw mut (*out).widget);
            Display::init(&raw mut (*out).display);
        })
    })
}
impl Screen {
    fn raw(&self) -> *mut Visit {
        self.visit.pointer().as_ptr()
    }
    fn lock(&self) -> Locked<'_> {
        // SAFETY: The stationary visit lives through the Screen borrow. Project
        // only the model, disjoint from render scratch and loop-only fields.
        let model = unsafe { &raw mut (*self.raw()).model };
        // SAFETY: UnsafeCell is transparent. Input and paint access the model
        // through Locked only, and row replacement excludes paint.
        browser_rows::Locked(unsafe { &*model.cast::<UnsafeCell<Publication>>() })
    }
    fn route(&self, app: &App, route: Option<Route>) {
        match route {
            Some(Route::Home) => {
                app.go_home(0, false);
            }
            Some(Route::Read(path)) => {
                app.open_path(path.bytes(), false);
            }
            Some(Route::Firmware(path)) => {
                self.result.set(path);
                app.input.borrow_mut().reset();
                app.navigation.queue(Transition::Pop);
            }
            Some(Route::Refresh) => app.request(false),
            _ => {}
        }
    }
}
impl application::Session for Screen {
    fn facts(&self) -> abi::LegacyFacts {
        abi::LegacyFacts {
            kind: abi::FILES,
            reader: 0,
            remote_input: 0,
            prevent_sleep: 0,
            exclusive_storage: 0,
            skip_delay: 0,
            input_over_page: 0,
        }
    }
    fn enter(&self, app: &App) {
        application::library_list::session::log(b"Entering activity: FileBrowser");
        let _guard = app.render_lock();
        app.request(false);
        unsafe { &mut *self.raw() }.enter(&&Card::default());
    }
    fn input(&self, app: &App, input: Input) {
        // SAFETY: The loop dispatches this frame to the current popup first.
        let frame = match unsafe { self.widget.input(app) } {
            Ok(frame) => frame,
            Err(input_response) => {
                let choice = self.chosen.replace(-1);
                let action = match choice {
                    0 => Some(Action::Open),
                    1 => Some(Action::Delete),
                    2 => Some(Action::Rename),
                    _ => None,
                };
                if let Some(action) = action {
                    let route = {
                        let _guard = app.render_lock();
                        let visit = unsafe { &mut *self.raw() };
                        if action == Action::Open {
                            self.display.forget_before_load(visit.activate());
                        }
                        visit.choose(&&Card::default(), action)
                    };
                    self.route(app, route);
                }
                if input_response.changed != 0 {
                    app.request(false);
                }
                return;
            }
        };
        let raw = self.raw();
        let mut lock = self.lock();
        use row_presenter::Lock;
        let (books, ready) =
            lock.with(|m| (m.state.picker == 0 && !m.gate.failed(), m.hits().is_some()));
        let g = frame.gesture(books, ready);
        let update = lock.with(|model| unsafe {
            Visit::update_model(
                model,
                &(*raw).rows,
                (*raw).directory.is_empty() || (*raw).directory.bytes() == b"/",
                input,
                g.touch,
                g.held,
                g.contact,
                (g.x, g.y),
            )
        });
        let effect = update.effect;
        if effect.invalidate != 0 {
            app.request(false);
        }
        if update.haptic != 0 {
            unsafe { (app.runtime.touch_feedback)(g.contact as u8) }
        }
        if !matches!(
            effect.kind,
            file::ROOT
                | file::PARENT
                | file::HOME
                | file::DIRECTORY
                | file::OPEN
                | file::PICK
                | file::OPTIONS
                | DELETE
                | CANCEL
        ) {
            return;
        }
        let route = {
            let _guard = app.render_lock();
            self.display.forget_before_load(effect);
            let visit = unsafe { &mut *raw };
            if effect.kind == file::OPTIONS {
                visit
                    .show_using(|headline, actions| {
                        use xp_core::i18n::ids::*;
                        let labels = [STR_OPEN, STR_DELETE, STR_RENAME]
                            .map(|id| dialog::translated_title(app, id).data);
                        // SAFETY: show_using terminates the headline, translations are static
                        // C strings, and the stationary result cell outlives the widget.
                        unsafe {
                            self.widget
                                .show(headline, &labels[..actions.len()], &self.chosen)
                        }
                    })
                    .map(|_| Route::Refresh)
            } else if effect.kind == DELETE {
                visit.choose(&&Card::default(), Action::Delete)
            } else {
                visit.navigate(&&Card::default(), effect)
            }
        };
        self.route(app, route);
    }
    fn render(&self, _token: &mut abi::RenderToken) -> bool {
        unsafe { self.display.render(self.raw(), self.lock(), &self.widget) }
    }
    fn exit(&self) {
        application::library_list::session::log(b"Exiting activity: FileBrowser");
        self.display.exit(unsafe { &mut *self.raw() });
    }
    fn take_result(&self) -> ActivityResult {
        ActivityResult::Firmware(self.result.take())
    }
    fn returned(&self, app: &App, result: ActivityResult) {
        let raw = self.raw();
        let card = &Card::default();
        // Both fields are loop-only. Do not borrow the visit or keep the
        // render token across SD writes, clipping work or cache invalidation.
        let reload = unsafe {
            complete(
                &mut (*raw).pending,
                (*raw).scratch.as_deref_mut(),
                &card,
                result,
            )
        };
        if let Some(reload) = reload {
            let guard = app.render_lock();
            self.display.forget();
            unsafe { (*raw).apply(&card, reload) };
            drop(guard);
            app.request(false);
        }
    }
    fn failed_push(&self) {
        let _guard = app().render_lock();
        unsafe { &mut *self.raw() }.failed_push();
    }
}
#[cfg(all(feature = "display-uc8253", crust_shipping))]
pub(in crate::app) use paint::{replay, replay_label};

#[cfg(all(feature = "serial-control", not(feature = "app-test")))]
impl crate::app::ControlScreen for Screen {
    fn control_screen(&self) -> crate::app::session_name::Screen {
        crate::app::session_name::Screen::Files
    }
}
