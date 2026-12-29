#![forbid(unsafe_code)]
//! Root policy on the shared list widgets. The shell lends only the model
//! under its lock. End the mutable command loan before presenting the list.
mod rows;
use crate::settings::section::Section;
use core::ffi::CStr;
use rows::Rows;
use xp_ui::{
    model::{self, Effect, EffectKind, Input, ListState},
    runtime::{Publication, SceneGate},
    scene::Error,
    settings::{
        hits,
        root::{Commands, Host, Log, Resources},
        view,
    },
};

pub struct Model {
    state: ListState,
    hits: hits::Layout,
    pub labels: [&'static CStr; 6],
    gate: SceneGate,
    pending_section: Option<Section>,
    effect: Effect,
    ready: bool,
    entered: bool,
    exited: bool,
}
pub struct Frame {
    pub snapshot: ListState,
    pub next: ListState,
    pub hits: hits::Layout,
    pub layout: view::Layout,
    pub labels: [&'static CStr; 6],
}

impl Model {
    pub fn new(initial_section: u8) -> Option<Self> {
        if initial_section > 6 {
            return None;
        }
        Some(Self {
            state: ListState::new(0),
            hits: hits::Layout::default(),
            labels: [c""; 6],
            gate: SceneGate::default(),
            pending_section: Section::from_byte(initial_section),
            effect: Effect::default(),
            ready: false,
            entered: false,
            exited: false,
        })
    }
}

pub trait Root {
    type Services: Host;
    fn host(&self) -> &Self::Services;
    fn model<R>(&self, f: impl FnOnce(&mut Model) -> R) -> R;
    fn open_section(&self, section: Section);
    fn selected(&self) -> i32 {
        self.model(|m| m.state.selected)
    }
    fn ready(&self) -> bool {
        self.model(|m| m.ready)
    }
    // Keep label storage and the model copy out of the Settings entry frame.
    #[inline(never)]
    fn rebuild_rows(&self) {
        let labels = super::menu::TITLES.map(|id| self.host().translate(id));
        self.model(|m| m.labels = labels);
    }
    fn enter(&self, commands: &mut Commands<<Self::Services as Host>::Memory>) -> bool {
        self.enter_with(|| self.reserve(commands, 32))
    }
    fn enter_with(&self, reserve: impl FnOnce() -> bool) -> bool {
        self.host().log(Log::Enter);
        self.model(|m| {
            m.ready = false;
            m.entered = false;
            m.exited = false;
            m.state = ListState::new(0);
        });
        if !reserve() {
            self.host().home();
            return false;
        }
        self.host().request_update();
        self.rebuild_rows();
        self.model(|m| m.entered = true);
        true
    }
    fn reserve(
        &self,
        commands: &mut Commands<<Self::Services as Host>::Memory>,
        count: u16,
    ) -> bool {
        let success = commands.reserve(count);
        if !success && count <= 128 {
            self.host().log(Log::Arena(usize::from(count) * 32));
        }
        success
    }
    fn returned(&self) {
        self.rebuild_rows();
        self.model(|m| {
            m.state.navigation_revision = m.state.navigation_revision.wrapping_add(1);
            m.ready = false;
        });
        self.host().request_update();
    }
    fn open(&self, section: Section) {
        self.model(|m| {
            m.state.selected = i32::from(section as u8);
            m.state.follow = 1;
            m.state.navigation_revision = m.state.navigation_revision.wrapping_add(1);
        });
        self.open_section(section);
    }
    fn reject(&self) {
        self.model(|m| {
            m.gate.reject();
            m.ready = false;
            m.effect = Effect::default();
            m.state.active = -1;
            m.state.pending_scroll = 0;
            m.state.last_repeat = 0;
            m.state.navigation_revision = m.state.navigation_revision.wrapping_add(1);
        });
    }
    fn input(&self, mut input: Input) {
        if self.model(|m| m.exited) {
            return;
        }
        if let Some(section) = self.model(|m| m.pending_section.take()) {
            self.open(section);
            return;
        }
        let admission = self.model(|m| m.gate.input(&input));
        if admission.retry {
            self.host().request_update();
            if input.released & model::BACK != 0 {
                self.host().home();
            }
        }
        if admission.consume {
            return;
        }
        let effect = self.model(|m| {
            if m.gate.failed() || !m.state.interest(input.now_ms).due(&input) {
                return None;
            }
            if m.ready && input.touch_flags != 0 {
                if let Some(hit) = m.hits.hit(input.touch_x, input.touch_y) {
                    input.action = hit.action;
                    input.value = hit.value;
                }
            }
            m.effect = m.state.update(input, 6, true);
            Some(m.effect)
        });
        let Some(effect) = effect else {
            return;
        };
        if self.model(|m| m.gate.failed()) {
            self.host().request_update();
            return;
        }
        if effect.invalidate != 0 {
            self.host().request_update();
        }
        // Rendering may reject while request_update wakes it; discard that action.
        let effect = self.model(|m| core::mem::take(&mut m.effect));
        match effect.kind {
            x if x == EffectKind::Cancel as u8 => self.host().home(),
            x if x == EffectKind::Activate as u8 => {
                if input.action != 0 && input.touch_flags & model::TOUCH_RELEASED != 0 {
                    self.host().haptic();
                }
                if let Ok(value) = u8::try_from(effect.value) {
                    if let Some(section) = Section::from_byte(value) {
                        self.open(section);
                    }
                }
            }
            x if x == EffectKind::Scroll as u8 => self.host().log(Log::Scroll(effect.value)),
            _ => {}
        }
    }
    fn admitted(&self) -> bool {
        self.model(|m| m.entered && !m.exited)
    }
    fn prepare(
        &self,
        frame: &mut Frame,
        commands: &mut Commands<<Self::Services as Host>::Memory>,
    ) -> Option<view::Prepared> {
        if !self.admitted() {
            return None;
        }
        self.prepare_admitted(frame, commands)
    }
    #[inline(never)]
    fn prepare_admitted(
        &self,
        frame: &mut Frame,
        commands: &mut Commands<<Self::Services as Host>::Memory>,
    ) -> Option<view::Prepared> {
        self.model(|m| {
            frame.snapshot = m.state;
            frame.labels = m.labels;
        });
        self.host().layout(&mut frame.layout);
        let mut rows = Rows {
            host: self.host(),
            labels: &frame.labels,
        };
        let prepared = loop {
            let (present, capacity) = (commands.present(), commands.capacity());
            if !present && !self.reserve(commands, capacity) {
                break Err(Error::Capacity);
            }
            let result = {
                view::prepare(
                    &frame.snapshot,
                    &frame.layout,
                    &mut rows,
                    6,
                    commands.slice(),
                    &mut frame.next,
                    &mut frame.hits,
                )
            };
            match result {
                Err(Error::Capacity) => {
                    let Some(next) = xp_ui::runtime::next_capacity(capacity, 32, 16, 128) else {
                        break result;
                    };
                    if !self.reserve(commands, next) {
                        break result;
                    }
                }
                _ => break result,
            }
        };
        let Ok(prepared) = prepared else {
            self.reject();
            self.host().log(Log::Build);
            return None;
        };
        Some(prepared)
    }
    fn present(
        &self,
        frame: &Frame,
        commands: &Commands<<Self::Services as Host>::Memory>,
        prepared: view::Prepared,
    ) -> bool {
        let mut rows = Rows {
            host: self.host(),
            labels: &frame.labels,
        };
        crate::scene::with_refresh(
            &commands.read()[..usize::from(prepared.command_count)],
            prepared.refresh,
            |scene| {
                let Some(_painted) = self.host().paint(scene, commands, &frame.labels, &mut rows)
                else {
                    self.host().log(Log::Paint);
                    self.reject();
                    return false;
                };
                let current = self.model(|m| {
                    let current = m.state.navigation_revision == frame.next.navigation_revision;
                    if m.gate.publish(current) == Publication::Current {
                        m.state.publish(&frame.next, frame.snapshot.pending_scroll);
                        m.hits = frame.hits;
                        m.ready = true;
                    } else {
                        m.ready = false;
                    }
                    current
                });
                if !current {
                    self.host().request_update();
                }
                self.host().refresh(prepared.refresh);
                true
            },
        )
    }
    fn exit(&self, commands: &mut Commands<<Self::Services as Host>::Memory>) {
        let first = self.model(|m| {
            m.ready = false;
            m.entered = false;
            !core::mem::replace(&mut m.exited, true)
        });
        if first {
            commands.clear();
            self.host().log(Log::Exit);
            self.host().theme_reload();
        }
    }
}
