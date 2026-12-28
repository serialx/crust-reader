//! Each push retains its own list, hits and replay strings. Only the loop
//! changes settings or starts sync. The render task samples the live clock.
mod paint;
mod sync;

use super::*;
use crate::app::settings::{painted::Frame, PaintedList};
use crust_app::settings::clock::{zones, Result as Edit, Screen};
extern "C" {
    fn xp_settings_set_timezone(rule: *const c_char);
}

fn active() -> u8 {
    let r = live();
    zones::active(r.get(at::clockTimezone), r.get(at::clockUtcOffsetQ))
}

fn apply_timezone() {
    let mut fixed = [0; 10];
    let rule = zones::TABLE[usize::from(active())].rule(live().get(at::clockDst), &mut fixed);
    // SAFETY: the HAL copies the terminated rule before returning.
    unsafe { xp_settings_set_timezone(rule.as_ptr()) }
}

// Boot applies the saved zone after loading settings in main.cpp.
#[no_mangle]
pub extern "C" fn xp_settings_apply_timezone() {
    apply_timezone();
}

struct Model {
    nav: Navigation,
    synced: [u8; 9],
}

struct Clock {
    app: &'static App,
    screen: Screen,
    count: u16,
    model: ModelCell<Model>,
    teardown: Cell<bool>,
    ready: AtomicBool,
    paint: UnsafeCell<paint::Paint>,
}

#[inline(never)]
pub(super) fn create(app: &'static App, screen: Screen) -> Option<Owner> {
    let (count, selected) = screen.initial(active);
    unsafe {
        Owner::session(|p: *mut Clock| {
            ptr::addr_of_mut!((*p).app).write(app);
            ptr::addr_of_mut!((*p).screen).write(screen);
            ptr::addr_of_mut!((*p).count).write(count);
            ModelCell::initialize(ptr::addr_of_mut!((*p).model), app.runtime, |m| {
                m.write(Model {
                    nav: Navigation {
                        state: xp_ui::model::ListState::new(selected),
                        ..Navigation::default()
                    },
                    synced: [0; 9],
                })
            });
            ptr::addr_of_mut!((*p).teardown).write(Cell::new(false));
            ptr::addr_of_mut!((*p).ready).write(AtomicBool::new(false));
            paint::Paint::init(ptr::addr_of_mut!((*p).paint).cast());
        })
    }
}

impl Clock {
    fn log(&self, enter: bool) {
        activity_log(self.app, self.screen.log(enter))
    }
    fn back(&self) {
        self.app.input.borrow_mut().reset();
        self.app.navigation.queue(Transition::Pop);
    }
    #[inline(never)]
    fn activate(&self, index: u16) {
        if !self.model.with(|m| m.nav.accepts(index)) {
            return;
        }
        match self
            .screen
            .activate(index, live(), super::super::save_edit, apply_timezone)
        {
            Edit::Stay => {}
            Edit::Back => self.back(),
            Edit::Redraw => self.app.request(false),
            Edit::Push(screen) => {
                if let Some(owner) = create(self.app, screen) {
                    self.app.input.borrow_mut().reset();
                    self.app.navigation.queue(Transition::Push(owner));
                }
            }
        }
    }
    fn synced_time(&self, out: &mut [u8; 9]) {
        let twelve = live().get(at::clockFormat) == 1;
        // SAFETY: the live clock provides the calendar and the output fits HH:MM AM and NUL.
        unsafe { self.time(twelve, out) };
    }

    unsafe fn time(&self, twelve: bool, out: &mut [u8; 9]) -> bool {
        let mut local = MaybeUninit::uninit();
        if (self.app.epub.local_calendar)(local.as_mut_ptr()) == 0 {
            return false;
        }
        let local = local.assume_init();
        crate::hal::clock::xp_hal_clock_format(
            out.as_mut_ptr(),
            out.len(),
            twelve,
            local.hour as u8,
            local.minute as u8,
        )
    }
}

impl Session for Clock {
    fn facts(&self) -> abi::LegacyFacts {
        abi::LegacyFacts {
            skip_delay: u8::from(self.screen == Screen::Sync),
            ..child_facts()
        }
    }
    fn enter(&self, _: &App) {
        self.log(true);
        let ready = unsafe { (*self.paint.get()).allocate(self.screen, self.count) };
        if ready {
            self.ready.store(true, Ordering::Release);
        }
        self.step(VisitScreen::Clock(self.screen).entered(ready, || self.connected()));
    }
    fn input(&self, _: &App, input: Input) {
        if self.screen == Screen::Sync {
            return self.sync_input(input);
        }
        match self.model.with(|m| m.nav.input(input, self.count)) {
            InputResult::Idle => {}
            InputResult::Back => self.back(),
            InputResult::Repaint => self.app.request(false),
            InputResult::Activate { index, haptic } => {
                if haptic {
                    unsafe { (self.app.runtime.touch_feedback)(0) }
                }
                self.activate(index);
            }
        }
    }
    fn render(&self, _: &mut abi::RenderToken) -> bool {
        if self.ready.load(Ordering::Acquire) {
            self.draw();
        }
        true
    }
    fn exit(&self) {
        self.ready.store(false, Ordering::Release);
        unsafe { (*self.paint.get()).release() };
        self.log(false);
        if self.teardown.get() {
            self.disconnect();
        }
    }
    fn take_result(&self) -> ActivityResult {
        completion(VisitScreen::Clock(self.screen))
    }
    fn returned(&self, _: &App, result: ActivityResult) {
        self.step(VisitScreen::clock_return(matches!(
            result,
            ActivityResult::SyncWifi(true)
        )));
    }
    fn failed_push(&self) {
        self.step(VisitScreen::Clock(self.screen).failed_push())
    }
}
impl Clock {
    fn step(&self, step: Step) {
        match step {
            Step::Back => self.back(),
            Step::Paint => self.app.request(false),
            Step::Connect => {
                self.teardown.set(true);
                if let Some(owner) = app::wifi::sync_child() {
                    self.app.input.borrow_mut().reset();
                    self.app.navigation.queue(Transition::Push(owner));
                } else {
                    self.back();
                }
            }
        }
    }
}

#[cfg(feature = "serial-control")]
impl crate::app::ControlScreen for Clock {
    fn control_screen(&self) -> crate::app::session_name::Screen {
        crate::app::session_name::Screen::Clock(self.screen)
    }
}
