//! Each push retains its own list, hits and replay strings. Only the loop
//! changes settings or starts sync. The render task samples the live clock.
mod paint;
mod sync;

use super::*;
use crate::app::settings::{painted::Frame, PaintedList};
use xp_ui::settings::{actions, clock::Screen};

use xp_ui::settings::clock::zones;

extern "C" {
    fn xp_settings_set_timezone(rule: *const c_char);
}

fn active() -> u8 {
    let r = record();
    zones::active(r.get(at::clockTimezone), r.get(at::clockUtcOffsetQ))
}

fn apply_timezone() {
    let mut fixed = [0; 10];
    let rule = zones::TABLE[usize::from(active())].rule(record().get(at::clockDst), &mut fixed);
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
    let (count, selected) = match screen {
        Screen::Menu => (5, 0),
        Screen::Timezone => (u16::from(zones::COUNT), i32::from(active())),
        Screen::Sync => (4, 0),
    };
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
        let message: &[u8] = match (self.screen, enter) {
            (Screen::Menu, true) => b"Entering activity: ClockSettings",
            (Screen::Menu, false) => b"Exiting activity: ClockSettings",
            (Screen::Timezone, true) => b"Entering activity: TimezonePicker",
            (Screen::Timezone, false) => b"Exiting activity: TimezonePicker",
            (Screen::Sync, true) => b"Entering activity: ClockSync",
            (Screen::Sync, false) => b"Exiting activity: ClockSync",
        };
        unsafe {
            (self.app.epub.log)(
                0,
                abi::Text::from_bytes(b"ACT"),
                abi::Text::from_bytes(message),
            )
        }
    }
    fn back(&self) {
        self.app.input.borrow_mut().reset();
        self.app.navigation.queue(Transition::Pop);
    }
    #[inline(never)]
    unsafe fn activate(&self, index: u16) {
        if !self.model.with(|m| m.nav.accepts(index)) {
            return;
        }
        let r = record();
        if self.screen == Screen::Timezone {
            let choice = actions::edit(TIMEZONE, index.into(), zones::COUNT);
            if choice.kind == SAVE_VALUE {
                r.set(at::clockTimezone, choice.value as u8);
                crate::settings::save::save();
                apply_timezone();
                self.back();
            }
            return;
        }
        let field = match index as u8 {
            CLOCK_TIMEZONE | CLOCK_SYNC => {
                let child = if index as u8 == CLOCK_TIMEZONE {
                    Screen::Timezone
                } else {
                    Screen::Sync
                };
                if let Some(owner) = create(self.app, child) {
                    self.app.input.borrow_mut().reset();
                    self.app.navigation.queue(Transition::Push(owner));
                }
                return;
            }
            CLOCK_DST => at::clockDst,
            CLOCK_FORMAT => at::clockFormat,
            CLOCK_SHOW_ON_HOME => at::clockShowInHeader,
            _ => return,
        };
        let edit = actions::edit(CLOCK, index.into(), r.get(field));
        if edit.kind == SAVE_VALUE {
            r.set(field, edit.value as u8);
            if index as u8 == CLOCK_DST {
                apply_timezone();
            }
            crate::settings::save::save();
            self.app.request(false);
        }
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
            // Only the Settings root and section select Settings on Home.
            kind: u8::MAX,
            skip_delay: u8::from(self.screen == Screen::Sync),
            ..unsafe { core::mem::zeroed() }
        }
    }
    fn enter(&self, _: &App) {
        self.log(true);
        if !unsafe { (*self.paint.get()).allocate(self.screen, self.count) } {
            return self.back();
        }
        self.ready.store(true, Ordering::Release);
        if self.screen == Screen::Sync && !self.connected() {
            self.teardown.set(true);
            if let Some(owner) = app::wifi::sync_child() {
                self.app.input.borrow_mut().reset();
                self.app.navigation.queue(Transition::Push(owner));
            } else {
                self.back();
            }
            return;
        }
        self.app.request(false);
    }
    fn input(&self, _: &App, input: Input) {
        if self.screen == Screen::Sync {
            return self.sync_input(input);
        }
        match self.model.with(|m| m.nav.input(input, self.count)) {
            InputResult::Idle => {}
            InputResult::Back => self.back(),
            InputResult::Repaint => self.app.request(false),
            InputResult::Activate { index, haptic } => unsafe {
                if haptic {
                    (self.app.runtime.touch_feedback)(0)
                }
                self.activate(index);
            },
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
        ActivityResult::Closed
    }
    fn returned(&self, _: &App, result: ActivityResult) {
        if let ActivityResult::SyncWifi(true) = result {
            return self.back();
        }
        self.app.request(false);
    }
    fn failed_push(&self) {
        if self.screen == Screen::Sync {
            self.back()
        } else {
            self.app.request(false)
        }
    }
}

#[cfg(feature = "serial-control")]
impl crate::app::ControlScreen for Clock {
    fn control_screen(&self) -> crate::app::session_name::Screen {
        crate::app::session_name::Screen::Clock(self.screen)
    }
}
