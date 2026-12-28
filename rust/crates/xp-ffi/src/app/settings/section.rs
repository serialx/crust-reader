//! One Settings visit. The loop task owns changes, including popup choices and
//! child returns. Only navigation crosses tasks under the short model lock.
//! The published row bank, command tail and presentation share RenderLock.
mod about;
mod buttons;
mod clock;
mod edits;
mod menu;
mod paint;
mod physical;
mod rows;

use super::{abi, App, NativeHost, NativeMemory, Owner, Transition};
use crate::app::{self, alloc::vec::Vec, dialog, ActivityResult, ModelCell, Services, Session};
use crate::font_sd::catalog;
use crate::settings::table::{live, screen_board};
use core::{
    cell::{Cell, UnsafeCell},
    ffi::{c_char, c_void, CStr},
    mem::MaybeUninit,
    ptr,
    sync::atomic::{AtomicBool, Ordering},
};
use crust_app::settings::store::schema::fact;
use crust_app::settings::store::values::at;
use crust_app::{
    settings::{
        ids::*,
        menu::Menu,
        screen::{self, Poll, Return, Screen as VisitScreen, Step},
        section::{
            rows::{Device, Entry, Group},
            Action, Edits, Field, FontResult, Row, Section, Visit,
        },
    },
    settings_widgets::{
        menu::menu_id,
        navigation::{InputResult, Navigation},
    },
};
use physical::Facts;
use xp_core::i18n::ids::*;
use xp_ui::{
    model::Input,
    settings::{
        protocol::{LAYOUTS, REMAP, SECTION},
        root::{Commands, Host},
        settings_ffi as list,
    },
};

fn completion(screen: VisitScreen) -> ActivityResult {
    match screen.result() {
        Return::Closed => ActivityResult::Closed,
        Return::SectionComplete => ActivityResult::SectionComplete,
    }
}

struct Editor {
    app: &'static App,
    section: Section,
    menu: Option<Menu>,
    group: Group,
    facts: Facts,
    visit: UnsafeCell<Visit>,
    model: ModelCell<Navigation>,
    bank: UnsafeCell<rows::Bank>,
    commands: UnsafeCell<Commands<NativeMemory>>,
    frame: UnsafeCell<paint::Frame>,
    ready: AtomicBool,
    popup: *mut c_void,
    calibration: Cell<bool>,
    #[cfg(not(feature = "band-only"))]
    redraw: AtomicBool,
}

#[inline(never)]
pub(in crate::app) fn create(
    app: &'static App,
    raw: u8,
    group: Group,
    menu: Option<Menu>,
) -> Option<Owner> {
    let visit = Visit::new(raw, group)?;
    unsafe {
        let popup = (app.epub.popup_open)();
        if popup.is_null() {
            return None;
        }
        let owner = Owner::session(|p: *mut Editor| {
            ptr::addr_of_mut!((*p).app).write(app);
            ptr::addr_of_mut!((*p).menu).write(menu);
            ptr::addr_of_mut!((*p).section).write(visit.section);
            ptr::addr_of_mut!((*p).group).write(group);
            ptr::addr_of_mut!((*p).facts).write(physical::facts());
            ptr::addr_of_mut!((*p).visit).write(UnsafeCell::new(visit));
            ModelCell::initialize(ptr::addr_of_mut!((*p).model), app.runtime, |m| {
                m.write(Navigation::default())
            });
            rows::Bank::init(ptr::addr_of_mut!((*p).bank).cast());
            ptr::addr_of_mut!((*p).commands).write(UnsafeCell::new(Commands::new()));
            ptr::addr_of_mut!((*p).frame).write_bytes(0, 1);
            ptr::addr_of_mut!((*p).ready).write(AtomicBool::new(false));
            ptr::addr_of_mut!((*p).popup).write(popup);
            ptr::addr_of_mut!((*p).calibration).write(Cell::new(false));
            #[cfg(not(feature = "band-only"))]
            ptr::addr_of_mut!((*p).redraw).write(AtomicBool::new(false));
        });
        if owner.is_none() {
            (app.epub.popup_close)(popup);
        }
        owner
    }
}
impl Drop for Editor {
    fn drop(&mut self) {
        unsafe { (self.app.epub.popup_close)(self.popup) }
    }
}

// Only the root and section views select Settings on Home.
fn child_facts() -> abi::LegacyFacts {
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

fn activity_log(app: &App, msg: &[u8]) {
    // SAFETY: the app logger borrows both slices synchronously.
    unsafe {
        app.epub
            .log_line(0, abi::Text::from_bytes(b"ACT"), abi::Text::from_bytes(msg))
    }
}

impl Editor {
    fn launch_failed(&self) {
        // SAFETY: only the loop task changes the visit and both callers have ended their borrows.
        unsafe { (*self.visit.get()).launch_failed() }
    }
    fn host(&self) -> NativeHost {
        NativeHost { app: self.app }
    }
    fn log(&self, msg: &[u8]) {
        activity_log(self.app, msg)
    }
    fn back(&self) {
        self.app.input.borrow_mut().reset();
        self.app.navigation.queue(Transition::Pop);
    }
    fn child(&self, menu: Menu) -> Option<Owner> {
        create(self.app, self.section as u8, Group::Root, Some(menu))
    }
    #[inline(never)]
    fn push(&self, action: Action) -> bool {
        use app::updates::{create as update, Launch};
        use crust_app::settings::buttons::Choice;
        let child = match action {
            Action::Child(ACTION_CLEAR_CACHE) => update(self.app, Launch::Cache),
            Action::Child(ACTION_CHECK_FOR_UPDATES) => update(self.app, Launch::Ota),
            Action::Child(ACTION_SD_FIRMWARE_UPDATE) => {
                update(self.app, Launch::Sd { recovery: false })
            }
            Action::Child(ACTION_DOWNLOAD_FONTS) => update(self.app, Launch::Fonts),
            Action::Child(ACTION_REMAP_FRONT_BUTTONS) => buttons::create(
                self.app,
                physical::facts().buttons,
                self.facts.fonts,
                Choice::Remap(Default::default()),
            ),
            Action::Child(ACTION_KEYBOARD_LAYOUTS) => {
                let fields = physical::facts().buttons;
                buttons::create(
                    self.app,
                    fields,
                    self.facts.fonts,
                    Choice::layouts(xp_ui::keyboard::enabled(
                        buttons::layouts(),
                        fields.language,
                    )),
                )
            }
            Action::Group(group) => create(self.app, SECTION_CONTROLS, group, None),
            Action::Child(ACTION_HOME_BUTTON) => self.child(Menu::Home),
            Action::Child(ACTION_CUSTOMISE_STATUS_BAR) => self.child(Menu::Status),
            Action::Child(ACTION_LANGUAGE) => self.child(Menu::Language),
            Action::Child(ACTION_ABOUT) => self.child(Menu::About),
            Action::Interval => {
                super::sleep_timeout(live().get(at::sleepTimeoutMinutes), self.facts.edge_buttons)
            }
            Action::Child(ACTION_OPDS_BROWSER) => {
                return app::catalog::device::push_settings(self.app)
            }
            Action::Child(ACTION_CLOCK_SETTINGS) => {
                clock::create(self.app, crust_app::settings::clock::Screen::Menu)
            }
            Action::Child(ACTION_BLUETOOTH) => return app::ble_settings::push(self.app),
            Action::Child(ACTION_KOREADER_SYNC) => return app::ko_settings::push(self.app),
            Action::Child(ACTION_TEXT_SETTINGS) => {
                app::TextSettings::new(self.app.runtime).map(Owner::TextSettings)
            }
            Action::Child(ACTION_NETWORK) => app::wifi::settings_child(),
            _ => return false,
        };
        let Some(child) = child else {
            return false;
        };
        self.app.input.borrow_mut().reset();
        self.app.navigation.queue(Transition::Push(child));
        true
    }
    #[inline(never)]
    unsafe fn activate(&self, index: u16) {
        if !self.model.with(|m| m.accepts(index)) {
            return;
        }
        if let Some(menu) = self.menu {
            return self.activate_menu(menu, index.into());
        }
        let bank = &*self.bank.get();
        if bank.calibration(index) {
            self.app.input.borrow_mut().reset();
            self.calibration.set(true);
            let [title, prompt, _] = physical::facts().calibration;
            self.message(title, prompt, &[STR_CANCEL, STR_CONFIRM]);
            return;
        }
        let row = bank.live(index);
        let folder = if matches!(row, Some(Row::Choice(Field::Dictionary, 0, 2))) {
            Some(CStr::from_ptr(bank.option(index, 1, &self.host())).to_bytes())
        } else {
            None
        };
        let action = (*self.visit.get()).activate(index, row, &mut edits::Store(self), folder);
        match action {
            Action::Picker(selected) => {
                let n = match row {
                    // The legacy edit decision uses a byte, but the widget
                    // receives every discovered name, even on a large card.
                    Some(Row::Choice(_, _, n)) => n,
                    _ => 3,
                };
                let title = bank.title(index).unwrap_or(STR_PLUGINS);
                self.show(title, 0, n, selected.into(), |i| {
                    bank.option(index, i, &self.host())
                });
            }
            Action::UiFont => self.font_picker(),
            Action::RebuildLibrary => self.rebuild_library(),
            Action::Child(_) | Action::Group(_) | Action::Interval => {
                if !self.push(action) {
                    self.failed_push();
                }
            }
            _ => {}
        }
        self.app.request(false);
    }
    #[inline(never)]
    fn poll(&self) {
        // SAFETY: Creation rejects null. The editor owns this popup until Drop.
        let out = unsafe {
            self.app
                .epub
                .popup_input(core::ptr::NonNull::new_unchecked(self.popup))
        };
        match screen::poll(
            out.consumed != 0,
            out.active != 0,
            out.changed != 0,
            || unsafe { (*self.visit.get()).waiting() },
        ) {
            Poll::Popup { dismissed, repaint } => {
                if dismissed {
                    self.calibration.set(false);
                    self.launch_failed();
                }
                if repaint {
                    self.app.request(false);
                }
                return;
            }
            Poll::Waiting => return,
            Poll::Sample => {}
        }
        let mut input = Input::default();
        unsafe { self.app.epub.input_snapshot(&mut input) };
        let count = unsafe { (*self.bank.get()).count() };
        match self.model.with(|m| m.input(input, count)) {
            InputResult::Idle => {}
            InputResult::Back => self.back(),
            InputResult::Repaint => self.app.request(false),
            InputResult::Activate { index, haptic } => unsafe {
                if haptic {
                    (self.app.runtime.touch_feedback)(0);
                }
                self.activate(index);
            },
        }
    }
}
impl Session for Editor {
    fn facts(&self) -> abi::LegacyFacts {
        if self.menu.is_some() {
            child_facts()
        } else {
            super::facts()
        }
    }
    #[inline(never)]
    fn enter(&self, _: &App) {
        self.log(
            self.menu
                .map_or(b"Entering activity: Settings" as &[u8], |m| m.log(true)),
        );
        unsafe {
            let commands = self.menu.map_or(48, |menu| {
                menu.commands() + super::painted::receipt_slots(menu_id(menu))
            });
            if !(*self.commands.get()).reserve(commands) {
                return self.back();
            }
            if let Some(menu) = self.menu {
                if !self.enter_menu(menu) {
                    return self.back();
                }
            } else {
                (*self.visit.get()).enter(&mut edits::Store(self));
            }
            if (*self.bank.get()).count() == 0 {
                return self.back();
            }
        }
        self.ready.store(true, Ordering::Release);
        self.app.request(false);
    }
    fn input(&self, _: &App, _: Input) {
        self.poll()
    }
    fn render(&self, _: &mut abi::RenderToken) -> bool {
        self.render_section();
        true
    }
    fn exit(&self) {
        self.ready.store(false, Ordering::Release);
        self.forget();
        unsafe {
            (*self.commands.get()).clear();
        }
        self.log(
            self.menu
                .map_or(b"Exiting activity: Settings" as &[u8], |m| m.log(false)),
        );
    }
    fn take_result(&self) -> ActivityResult {
        completion(VisitScreen::editor(self.menu))
    }
    fn returned(&self, _: &App, result: ActivityResult) {
        let minutes = if let ActivityResult::Dialog(Some(dialog::Result::Interval(n))) = result {
            Some(n as u8)
        } else {
            None
        };
        unsafe {
            (*self.visit.get()).returned(minutes, &mut edits::Store(self));
        }
        self.app.request(false);
    }
    fn failed_push(&self) {
        self.launch_failed();
        self.app.request(false);
    }
}

#[cfg(all(feature = "serial-control", not(feature = "app-test")))]
impl crate::app::ControlScreen for Editor {
    fn control_screen(&self) -> crate::app::session_name::Screen {
        use crate::app::session_name::Screen;
        self.menu.map_or(Screen::Settings, Screen::Menu)
    }
}

pub(in crate::app) unsafe fn refresh_plugins() {
    crate::plugin::scan::refresh(
        crate::settings::table::record().get(xp_ui::settings::table::record::at::pluginsEnabled)
            != 0,
    );
}
pub(in crate::app) unsafe fn restore_ui_font(app: &App) {
    catalog::xp_sd_catalog_dirty(
        app.resources.font_owner.get().cast(),
        1,
        cfg!(feature = "vector-fonts"),
    );
    edits::bind_ui(
        app,
        &physical::facts().fonts,
        crate::settings::table::record()
            .field(xp_ui::settings::table::record::at::uiFontFamilyName)
            .cast(),
    );
}

pub(in crate::app) fn disconnect_update() -> bool {
    physical::disconnect()
}
