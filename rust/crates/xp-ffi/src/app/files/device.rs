//! The App token protects row replacement, child effects and source lifetime.
//! Input and rendering share only the short publication critical section.
use super::*;
use crate::app::{self as application, row_presenter, stable_owner::StableOwner, Transition};
use core::{
    cell::UnsafeCell,
    ffi::c_void,
    ptr::{self, NonNull},
};
use presentation::{Action, Chrome, Loan};
use xp_ui::home::file_view::{self, Layout};
mod card;
pub(in crate::app) fn cache_path(path: &[u8]) -> Option<Text> {
    (&Card::default()).cache_path(path)
}
mod paint;
pub(in crate::app) use card::Card;
pub(in crate::app) use paint::Display;

#[repr(C)]
pub(in crate::app) struct Gesture {
    pub(in crate::app) x: i16,
    pub(in crate::app) y: i16,
    pub(in crate::app) touch: bool,
    pub(in crate::app) held: bool,
    pub(in crate::app) contact: bool,
}

#[repr(C)]
pub(in crate::app) struct Physical {
    error: unsafe extern "C" fn(*mut c_void) -> bool,
    rmdir: unsafe extern "C" fn(*const u8) -> bool,
    pub(in crate::app) init: unsafe extern "C" fn(*mut c_void),
    pub(in crate::app) destroy: unsafe extern "C" fn(*mut c_void),
    show: unsafe extern "C" fn(*mut c_void, *const u8, *const *const u8, i32, *mut i32),
    pub(in crate::app) gesture: unsafe extern "C" fn() -> Gesture,
    layout: unsafe extern "C" fn(*mut Layout, *mut bool, *mut bool),
    pub(in crate::app) map: unsafe extern "C" fn(*mut *const u8),
    #[cfg(any(
        not(feature = "band-only"),
        all(feature = "display-uc8253", target_os = "none")
    ))]
    masks: [*const u8; 5],
    #[cfg(all(feature = "display-uc8253", target_os = "none"))]
    masks32: [*const u8; 5],
}
const _: () = {
    let word = size_of::<usize>();
    assert!(mem::offset_of!(Physical, map) == 7 * word);
    #[cfg(any(
        not(feature = "band-only"),
        all(feature = "display-uc8253", target_os = "none")
    ))]
    assert!(mem::offset_of!(Physical, masks) == 8 * word);
    #[cfg(all(feature = "display-uc8253", target_os = "none"))]
    assert!(mem::offset_of!(Physical, masks32) == 13 * word);
};
// SAFETY: Loop-task only. The physical probes retain neither coordinate.
pub(in crate::app) unsafe fn gesture(app: &App, books: bool, ready: bool) -> Gesture {
    let home = application::home_action();
    let mut g = (XP_FILES_PHYSICAL.gesture)();
    g.held = books && application::buttons::long(application::buttons::CONFIRM, 1000, home);
    if ready {
        let (mut x, mut y) = (0, 0);
        if (app.epub.input_screen_point)(0, &mut x, &mut y) != 0 {
            g.contact = true;
            g.x = x as i16;
            g.y = y as i16;
        }
    }
    g
}
extern "C" {
    pub(in crate::app) static XP_FILES_PHYSICAL: Physical;
}

fn app() -> &'static App {
    // The App owns every Screen and outlives all presentation loans.
    application::app().unwrap_or_else(|| crate::abort())
}

type Visit = Session<u32>;
type Publication = Model<State, hits::Layout, u32>;
struct Screen {
    visit: StableOwner<Visit>,
    result: core::cell::Cell<Option<Text>>,
    chosen: core::cell::Cell<i32>,
    widget: UnsafeCell<mem::MaybeUninit<[usize; 180]>>,
    display: Display,
}

pub(in crate::app) fn create(launch: Launch<'_>) -> Option<Owner> {
    Visit::launch(launch, |visit| unsafe {
        Owner::session(|out: *mut Screen| {
            (&raw mut (*out).visit).write(visit.into());
            (&raw mut (*out).result).write(Default::default());
            (&raw mut (*out).chosen).write(core::cell::Cell::new(-1));
            (XP_FILES_PHYSICAL.init)((&raw mut (*out).widget).cast());
            Display::init(&raw mut (*out).display);
        })
    })
}
impl Drop for Screen {
    fn drop(&mut self) {
        unsafe { (XP_FILES_PHYSICAL.destroy)(self.widget.get().cast()) }
    }
}

struct Widget(*mut c_void);
impl Widget {
    fn active(&self) -> bool {
        unsafe { (app().epub.popup_active)(self.0) != 0 }
    }
    fn show(&self, headline: &[u8], actions: &[Action], chosen: &core::cell::Cell<i32>) {
        use xp_core::i18n::ids::*;
        let labels = [STR_OPEN, STR_DELETE, STR_RENAME]
            .map(|id| unsafe { app().resources.translate_terminated(id).text().data });
        unsafe {
            (XP_FILES_PHYSICAL.show)(
                self.0,
                headline.as_ptr(),
                labels.as_ptr(),
                actions.len() as i32,
                chosen.as_ptr(),
            )
        };
    }
}

struct Locked(*mut Publication);
impl row_presenter::Lock<State, hits::Layout, u32> for Locked {
    fn with<T>(&mut self, f: impl FnOnce(&mut Publication) -> T) -> T {
        // Same critical section as App signals, no nested loans.
        app().signals.with(|_| unsafe { f(&mut *self.0) })
    }
}
impl Screen {
    fn log(&self, message: &[u8]) {
        let leaves = app().epub;
        unsafe {
            if leaves.log_on(0) != 0 {
                leaves.log_line(
                    0,
                    abi::Text::from_bytes(b"ACT"),
                    abi::Text::from_bytes(message),
                )
            }
        }
    }
    fn raw(&self) -> *mut Visit {
        self.visit.pointer().as_ptr()
    }
    fn widget(&self) -> Widget {
        Widget(self.widget.get().cast())
    }
    fn route(&self, app: &App, route: Option<Route>) {
        match route {
            Some(Route::Home) => {
                app.go_home(0, false);
            }
            Some(Route::Read(path)) => {
                app.navigate(abi::Launch::new(
                    abi::READER,
                    abi::LaunchPayload::Reader(abi::ReaderLaunch {
                        path: path.wire(),
                        fast_initial: 0,
                    }),
                ));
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
            ..unsafe { mem::zeroed() }
        }
    }
    fn enter(&self, app: &App) {
        self.log(b"Entering activity: FileBrowser");
        let _guard = app.render_lock();
        app.request(false);
        unsafe { &mut *self.raw() }.enter(&&Card::default());
    }
    fn input(&self, app: &App, input: Input) {
        let widget = self.widget();
        let input_response = unsafe { app.epub.popup_input(NonNull::new_unchecked(widget.0)) };
        if input_response.consumed != 0 {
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
        let raw = self.raw();
        let mut lock = Locked(unsafe { &raw mut (*raw).model });
        use row_presenter::Lock;
        let (books, ready) =
            lock.with(|m| (m.state.picker == 0 && !m.gate.failed(), m.hits().is_some()));
        let g = unsafe { gesture(app, books, ready) };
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
                    .show_using(|h, a| widget.show(h, a, &self.chosen))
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
        unsafe { self.display.render(self.raw(), self.widget()) }
    }
    fn exit(&self) {
        self.log(b"Exiting activity: FileBrowser");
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
            app.request(true);
        }
    }
    fn failed_push(&self) {
        let _guard = app().render_lock();
        unsafe { &mut *self.raw() }.failed_push();
    }
}
#[cfg(all(feature = "display-uc8253", target_os = "none"))]
pub(in crate::app) use paint::{icon_bits, numbered_icon, replay, replay_label};

#[cfg(all(feature = "serial-control", not(feature = "app-test")))]
impl crate::app::ControlScreen for Screen {
    fn control_screen(&self) -> crate::app::session_name::Screen {
        crate::app::session_name::Screen::Files
    }
}
