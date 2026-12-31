//! The loop task owns radio mutations. RenderLock protects the rows and their
//! borrowed strings. The short model lock publishes navigation and hits together.
use super::{
    abi,
    alloc::{boxed::Box, vec::Vec},
    settings::{NativeHost, NativeMemory},
    stable_owner::allocate,
    App, ModelCell, Services, Transition,
};
use crate::ui_settings::ble::Screen;
use core::{
    cell::{Cell, UnsafeCell},
    ptr,
};
use xp_ui::{
    model::{self, EffectKind, Input, ListState},
    runtime::SceneGate,
    settings::{
        hits,
        protocol::{BleUpdate::*, *},
        root::{Commands, Host},
        settings_ffi as list,
    },
};
#[cfg(feature = "app-test")]
mod harness;
#[cfg(not(feature = "app-test"))]
mod paint;
mod rows;

struct Model {
    state: ListState,
    hits: hits::Layout,
    gate: SceneGate,
    ready: bool,
}
pub(super) struct Editor {
    app: &'static App,
    model: ModelCell<Model>,
    screen: UnsafeCell<Screen>,
    visit: Cell<u32>,
    #[cfg(feature = "app-test")]
    observed: Cell<Option<harness::Actions>>,
    bank: UnsafeCell<rows::Bank>,
    commands: UnsafeCell<Commands<NativeMemory>>,
    #[cfg(not(feature = "app-test"))]
    frame: UnsafeCell<paint::Frame>,
}

#[cfg(not(feature = "app-test"))]
#[inline(never)]
pub(super) fn push(app: &'static App) -> bool {
    let Some(owner) = create(app) else {
        return false;
    };
    let owner: Box<dyn super::Session> = owner;
    app.input.borrow_mut().reset();
    app.navigation
        .queue(Transition::Push(super::Owner::Session(owner.into())));
    true
}

fn create(app: &'static App) -> Option<Box<Editor>> {
    // Initialize the large, stable buffers in place. No radio access before entry.
    unsafe {
        allocate(|p: *mut Editor| {
            ptr::addr_of_mut!((*p).app).write(app);
            ptr::addr_of_mut!((*p).visit).write(Cell::new(0));
            #[cfg(feature = "app-test")]
            ptr::addr_of_mut!((*p).observed).write(Cell::new(None));
            ptr::addr_of_mut!((*p).screen).write_bytes(0, 1);
            ptr::addr_of_mut!((*p).commands).write(UnsafeCell::new(Commands::new()));
            ModelCell::initialize(ptr::addr_of_mut!((*p).model), app.runtime, |m| {
                ptr::addr_of_mut!((*m).state).write(ListState::new(0));
                ptr::addr_of_mut!((*m).hits).write_bytes(0, 1);
                ptr::addr_of_mut!((*m).gate).write(SceneGate::default());
                ptr::addr_of_mut!((*m).ready).write(false);
            });
            rows::Bank::init(ptr::addr_of_mut!((*p).bank).cast());
            #[cfg(not(feature = "app-test"))]
            ptr::addr_of_mut!((*p).frame).write_bytes(0, 1);
        })
    }
}
impl Editor {
    fn log(&self, msg: &[u8]) {
        unsafe {
            self.app
                .epub
                .log_line(0, abi::Text::from_bytes(b"ACT"), abi::Text::from_bytes(msg))
        }
    }
    #[inline(never)]
    pub(super) fn enter(&self) {
        self.log(b"Entering activity: BleSettings");
        // App publishes the target before enter. Exclude a concurrent paint
        // when allocating or checking the render task's command arena.
        let allocated = {
            let _guard = self.app.render_lock();
            unsafe { (*self.commands.get()).reserve(48) }
        };
        if !allocated {
            return self.back();
        }
        self.app.request(false);
        self.visit.set(self.app.navigation.visit());
        self.step(BLE_VISIT, 0);
        self.refresh();
    }
    pub(super) fn exit(&self) {
        // App::before_screen_change owns shutdown, including refusal and retry.
        #[cfg(not(feature = "app-test"))]
        self.forget();
        unsafe { (*self.commands.get()).clear() };
        self.log(b"Exiting activity: BleSettings");
    }
    fn step(&self, event: u8, value: i32) -> BleUpdate {
        unsafe { (*self.screen.get()).step(event, value) }
    }
    fn reset(&self) {
        self.model.with(|m| {
            let revision = m.state.navigation_revision;
            m.state = ListState::new(0);
            m.state.navigation_revision = revision.wrapping_add(1);
        });
    }
    #[inline(never)]
    fn refresh(&self) {
        {
            let _guard = self.app.render_lock();
            let bank = unsafe { &mut *self.bank.get() };
            let ok = unsafe { bank.refresh(NativeHost { app: self.app }, &mut *self.screen.get()) };
            if !ok {
                bank.list.count = 0;
                bank.list.rows = ptr::null();
            }
            let n = bank.list.count;
            self.model.with(|m| {
                if m.state.selected >= i32::from(n) {
                    list::select(&mut m.state, i32::from(n) - 1, n);
                }
            });
        }
        #[cfg(feature = "app-test")]
        self.log(b"repaint");
        self.app.request(false);
    }
    fn back(&self) {
        match self.step(BLE_BACK, 0) {
            Finish => {
                #[cfg(feature = "app-test")]
                self.log(b"finish");
                self.app.input.borrow_mut().reset();
                self.app.navigation.queue(Transition::Pop);
                return;
            }
            Reset => self.reset(),
            _ => {}
        }
        self.refresh()
    }
    fn mapping(&self) -> bool {
        unsafe { (*self.screen.get()).model.view == BLE_VIEW_MAPPING }
    }
    fn clear(&self, index: i32) {
        #[cfg(feature = "app-test")]
        if let Some(mut actions) = self.observed.get() {
            actions.cleared = index;
            self.observed.set(Some(actions));
            return;
        }
        if self.mapping() && matches!(self.step(BLE_CLEAR, index), Repaint) {
            self.refresh()
        }
    }
    fn activate(&self, index: i32) {
        #[cfg(feature = "app-test")]
        if let Some(mut actions) = self.observed.get() {
            actions.activated = index;
            self.observed.set(Some(actions));
            return;
        }
        // The loop task alone refreshes the bank. Keep no row borrow over an edit.
        let (code, n) = unsafe {
            let bank = self.bank.get();
            let i = index as usize;
            let count = (*bank).list.count;
            if i >= usize::from(count) || (*bank).rows[i].enabled == 0 {
                return;
            }
            ((*bank).codes[i], count)
        };
        self.model.with(|m| list::select(&mut m.state, index, n));
        let update = self.step(BLE_ACTIVATE, i32::from(code));
        if matches!(update, OpenMenu | OpenScan | OpenPaired | OpenMapping) {
            let _guard = self.app.render_lock();
            if self.model.with(|m| m.gate.failed()) {
                return self.app.request(false);
            }
            self.step(BLE_SHOW, i32::from(update as u8 - OpenMenu as u8));
            self.reset()
        }
        self.refresh()
    }
    #[inline(never)]
    pub(super) fn input(&self) {
        let visit = self.app.navigation.visit();
        if visit != self.visit.get() && {
            let _guard = self.app.render_lock();
            unsafe { (*self.commands.get()).present() }
        } {
            self.visit.set(visit);
            self.step(BLE_VISIT, 0);
        }
        self.list_input();
        // Even rejected input and Finish reach this poll before navigation drains.
        match self.step(BLE_POLL, 0) {
            RepaintThenCheck => {
                self.refresh();
                if matches!(self.step(BLE_CHECK_STATUS, 0), Repaint) {
                    self.refresh()
                }
            }
            Repaint => self.refresh(),
            _ => {}
        }
    }
    fn sample(&self) -> Input {
        let mut input = Input::default();
        unsafe { self.app.epub.input_snapshot(&mut input) };
        input
    }
    fn blocked(&self) -> bool {
        if !self.model.with(|m| m.gate.needs_input()) {
            return false;
        }
        let input = self.sample();
        let (admission, failed) = self.model.with(|m| (m.gate.input(&input), m.gate.failed()));
        if admission.retry {
            self.app.request(false)
        }
        if failed && input.released & model::BACK != 0 {
            self.back()
        }
        admission.consume
    }
    #[inline(never)]
    fn list_input(&self) {
        if self.blocked() {
            return;
        }
        if self.mapping() && unsafe { self.app.epub.mapping_clear_pressed() } {
            self.clear(self.model.with(|m| m.state.selected));
        }
        let (mut x, mut y) = (0, 0);
        let long = self.model.with(|m| m.ready)
            && unsafe { (self.app.epub.input_screen_point)(0, &mut x, &mut y) } != 0;
        if self.blocked() {
            return;
        }
        let mut input = self.sample();
        let n = unsafe { (*self.bank.get()).list.count };
        let Some(effect) = self.model.with(|m| {
            if m.gate.failed() || !long && !m.state.interest(input.now_ms).due(&input) {
                return None;
            }
            if long {
                if !m.ready {
                    return None;
                }
                input.value = m.hits.hit(x as i16, y as i16)?.value;
                input.action = 2;
            } else if m.ready && input.touch_flags != 0 {
                if let Some(hit) = m.hits.hit(input.touch_x, input.touch_y) {
                    input.action = hit.action;
                    input.value = hit.value;
                }
            }
            Some(list::update(Some(&mut m.state), Some(&input), n))
        }) else {
            return;
        };
        if self.model.with(|m| m.gate.failed()) {
            return self.app.request(false);
        }
        #[cfg(feature = "app-test")]
        if input.released != 0 {
            self.log(b"list");
        }
        if effect.invalidate != 0 {
            self.app.request(false)
        }
        if effect.kind == EffectKind::Cancel as u8 {
            self.back()
        } else if effect.kind == EffectKind::Activate as u8 {
            if input.action != 0 && input.touch_flags & model::TOUCH_RELEASED != 0 {
                unsafe { (self.app.runtime.touch_feedback)(0) }
            }
            self.activate(effect.value);
        } else if effect.kind == 4 {
            if long {
                unsafe { (self.app.runtime.touch_feedback)(1) }
            }
            self.clear(effect.value);
        }
    }
}

#[cfg(not(feature = "app-test"))]
impl super::Session for Editor {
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
        self.enter()
    }
    fn exit(&self) {
        self.exit()
    }
    fn input(&self, _: &App, _: Input) {
        self.input()
    }
    fn render(&self, _: &mut abi::RenderToken) -> bool {
        self.render();
        true
    }
    fn take_result(&self) -> super::ActivityResult {
        super::ActivityResult::Dismissed
    }
    fn returned(&self, _: &App, _: super::ActivityResult) {}
    fn failed_push(&self) {}
}

#[cfg(all(feature = "serial-control", not(feature = "app-test")))]
impl crate::app::ControlScreen for Editor {
    fn control_screen(&self) -> crate::app::session_name::Screen {
        crate::app::session_name::Screen::Bluetooth
    }
}
