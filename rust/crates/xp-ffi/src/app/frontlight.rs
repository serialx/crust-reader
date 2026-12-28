//! The app owns the sheet and retains its parent until the queued pop.
use super::{
    abi, dialog::Fonts, resources::Buffer, stable_owner, App, ModelCell, Owner, StableOwner,
    Target, Transition,
};
use core::{
    mem::{size_of, MaybeUninit},
    ptr,
};
use xp_ui::{
    ffi,
    model::{self, EffectKind, Input},
    runtime::SceneGate,
    scene::{Command, Interaction},
    utility::{
        self,
        panel::{self, Output},
        Feedback, State,
    },
};

use crate::settings::table::record;
use xp_ui::settings::table::record::at;

unsafe extern "C" {
    safe fn xp_panel_toggle() -> bool;
    safe fn xp_panel_brightness() -> u8;
    safe fn xp_panel_warmth() -> u8;
    safe fn xp_panel_has_warmth() -> bool;
    safe fn xp_panel_has_touch() -> bool;
    pub(crate) safe fn xp_panel_orientation() -> u8;
    safe fn xp_panel_set_warmth(value: u8);
    safe fn xp_panel_promote();
    safe fn xp_panel_log(entering: bool);
}

#[derive(PartialEq, Eq)]
enum Switch {
    None,
    Light,
    Night,
    Touch,
}

fn switch() -> Switch {
    if !xp_panel_toggle() {
        return Switch::None;
    }
    match record().get(at::slideSwitchAction) {
        0 => Switch::Light,
        1 => Switch::Night,
        2 => Switch::Touch,
        _ => Switch::None,
    }
}

fn sample(s: &mut State) {
    let r = record();
    s.inverted = r.get(at::screenInverted);
    s.orientation = r.get(at::orientation);
    s.touch_mode = r.get(at::touchReaderControls);
    s.switch_owns_light = u8::from(switch() == Switch::Light);
}

#[derive(Default)]
struct Model {
    state: State,
    feedback: Feedback,
    gate: SceneGate,
    pending: utility::Update,
    arena: Option<Buffer>,
    commands: u16,
    capacity: u16,
    hits: *const Interaction,
    count: usize,
    clean_parent: bool,
}
pub(super) struct Panel {
    model: ModelCell<Model>,
}

pub(super) fn facts() -> abi::LegacyFacts {
    abi::LegacyFacts {
        kind: abi::FRONTLIGHT_PANEL,
        reader: 0,
        remote_input: 0,
        prevent_sleep: 0,
        exclusive_storage: 0,
        skip_delay: 0,
        input_over_page: 0,
    }
}

#[inline(never)]
pub(super) fn create(app: &App) -> Option<Owner> {
    unsafe {
        stable_owner::allocate(|p: *mut Panel| {
            ptr::addr_of_mut!((*p).model).write(ModelCell::new(Model::default(), app.runtime));
        })
        .map(StableOwner::from)
        .map(Owner::Panel)
    }
}

#[no_mangle]
pub extern "C" fn xp_app_push_frontlight() -> bool {
    let Some(app) = super::app() else {
        return false;
    };
    let Some(panel) = create(app) else {
        return false;
    };
    app.input.borrow_mut().reset();
    app.navigation.queue(Transition::Push(panel));
    true
}

pub(super) fn finish(app: &App) {
    app.input.borrow_mut().reset();
    app.navigation.queue(Transition::Pop);
}

#[inline(never)]
pub(super) fn deliver(parent: Target, cancelled: bool) {
    if let Target::Epub(epub) = parent {
        let result = abi::XpAppResultView {
            original: ptr::null(),
            kind: 0,
            cancelled: cancelled.into(),
            value: abi::XpAppResultPayload { unsigned_value: 0 },
        };
        unsafe { epub.as_ref().child_result(Some(&result)) };
    }
}

impl Panel {
    pub(super) fn cancelled(&self) -> bool {
        // Pop samples the result under RenderLock, before exit releases the arena.
        self.model.with(|m| m.arena.is_none())
    }
    #[inline(never)]
    pub(super) fn enter(&self, app: &App) {
        unsafe {
            let mut s = State {
                kind: utility::Screen::Frontlight as u8,
                light_unavailable: u8::from((app.runtime.frontlight_present)() == 0),
                ..State::default()
            };
            let mut status = MaybeUninit::uninit();
            crate::ble_runtime::xp_ble_status(status.as_mut_ptr());
            s.ble_compiled = u8::from(status.assume_init().compiled_in);
            s.ble_enabled = record().get(at::ble);
            let (commands, hits) =
                panel::capacities(&s, xp_panel_has_warmth(), xp_panel_has_touch());
            s.brightness = xp_panel_brightness();
            s.warmth = xp_panel_warmth();
            s.light_on = app.runtime.frontlight_state();
            sample(&mut s);
            xp_panel_log(true);
            let bytes = commands as usize * size_of::<Command>()
                + 2 * hits as usize * size_of::<Interaction>();
            let arena = Buffer::allocate(app.resources, 0, bytes);
            if let Some(buf) = &arena {
                buf.as_ptr().write_bytes(0, bytes);
            }
            let ok = arena.is_some() && s.init();
            self.model.with(|m| {
                m.state = s;
                m.arena = arena;
                m.commands = commands;
                m.capacity = hits;
            });
            if ok {
                app.request(false)
            } else {
                finish(app)
            }
        }
    }

    #[inline(never)]
    pub(super) fn exit(&self, app: &App) {
        let (s, clean) = self.model.with(|m| (m.state, m.clean_parent));
        let r = record();
        let changed = panel::changed(
            &s,
            r.get(at::frontlightBrightness),
            r.get(at::frontlightWarmth),
            r.get(at::frontlightOn),
        );
        // SAFETY: the app keeps the board probe installed through panel exit.
        let present = unsafe { (app.runtime.frontlight_present)() } != 0;
        if present && changed {
            r.set(at::frontlightBrightness, s.brightness);
            r.set(at::frontlightWarmth, s.warmth);
            if s.light_changed != 0 {
                r.set(at::frontlightOn, s.light_on);
            }
            crate::settings::save::save();
        }
        if clean {
            xp_panel_promote();
        }
        drop(self.model.with(|m| m.arena.take()));
        xp_panel_log(false);
    }

    #[inline(never)]
    pub(super) fn input(&self, app: &App, input: Input) {
        let admission = self.model.with(|m| m.gate.input(&input));
        if admission.retry {
            app.request(false);
        }
        if admission.consume {
            if input.released & model::BACK != 0 && self.model.with(|m| m.gate.failed()) {
                finish(app);
            }
            return;
        }
        let Some(invalidate) = self.model.with(|m| {
            if m.gate.failed() || !m.state.interest(input.now_ms).due(&input) {
                return None;
            }
            // Only the published bank is readable, and only while holding the model lock.
            let hits = (!m.hits.is_null())
                .then(|| unsafe { core::slice::from_raw_parts(m.hits, m.count) });
            sample(&mut m.state);
            m.pending = m.state.update(&input, hits, &m.feedback);
            Some(m.pending.navigation.invalidate != 0)
        }) else {
            return;
        };
        if self.model.with(|m| m.gate.failed()) {
            app.request(false);
            return;
        }
        if invalidate {
            app.request(false);
        }
        // A paint rejected after invalidation also discards the queued effect.
        let (effect, s) = self
            .model
            .with(|m| (core::mem::take(&mut m.pending), m.state));
        panel::apply(&s, effect.writes, |output| unsafe {
            match output {
                Output::Brightness(value) => {
                    let light = (app.runtime.light_state)();
                    if crate::hal::xp_hal_light_brightness(light, value) {
                        (app.runtime.light_output)(crate::hal::xp_hal_light_output(light));
                    }
                }
                Output::Warmth(value) => xp_panel_set_warmth(crate::hal::xp_hal_percent(value)),
                Output::Light(on) => app.runtime.frontlight_set(on),
                Output::Screen(inverted, orientation, touch) => {
                    let r = record();
                    r.set(at::screenInverted, inverted);
                    r.set(at::orientation, orientation);
                    r.set(at::touchReaderControls, touch);
                }
                Output::Ble(enabled) => record().set(at::ble, enabled),
                Output::StopBle => {
                    crate::ble_runtime::xp_ble_switch_off();
                }
                Output::Save => {
                    crate::settings::save::save();
                }
                Output::CleanParent => self.model.with(|m| m.clean_parent = true),
            }
        });
        if effect.navigation.reserved[0] != 0 {
            unsafe { (app.runtime.touch_feedback)(0) };
        }
        if effect.navigation.kind == EffectKind::Cancel as u8 {
            finish(app);
        }
    }

    #[inline(never)]
    pub(super) fn render(&self, app: &App) -> bool {
        if !unsafe { self.paint(app) } {
            self.model.with(|m| {
                if cfg!(feature = "band-only") {
                    m.gate.reject_until_input();
                } else {
                    m.gate.reject();
                }
                m.pending = utility::Update::default();
                m.hits = ptr::null();
                m.state.active_action = 0;
                m.state.contact_held = 0;
                m.state.dragging = 0;
                m.state.flash_pending = 0;
                m.state.last_drag_x = -1;
                m.state.last_repeat = 0;
            });
        }
        true
    }

    // The render lock excludes exit and other paints. The scene borrows the
    // arena and the two formatted labels only until synchronous paint returns.
    unsafe fn paint(&self, app: &App) -> bool {
        let Some((mut s, mut feedback, build)) = self.model.with(|m| {
            let commands = m.arena.as_ref()?.as_ptr().cast::<Command>();
            // Two banks follow the command array. Until publication only the
            // bank not lent to input may be overwritten.
            let first = commands.add(m.commands as usize).cast::<Interaction>();
            let hits = if m.hits == first {
                first.add(m.capacity as usize)
            } else {
                first
            };
            Some((
                m.state,
                m.feedback,
                ffi::Buffer {
                    commands,
                    hits,
                    command_capacity: m.commands,
                    hit_capacity: m.capacity,
                },
            ))
        }) else {
            return false;
        };
        let owner = switch();
        if owner == Switch::Light {
            s.light_on = app.runtime.frontlight_state();
        }
        if owner == Switch::Night {
            s.inverted = record().get(at::screenInverted);
        }
        if owner == Switch::Touch {
            s.touch_mode = record().get(at::touchReaderControls);
        }
        let mut facts = MaybeUninit::<utility::Facts>::uninit();
        (app.resources.theme_snapshot)(ptr::null_mut(), facts.as_mut_ptr());
        let facts = facts.assume_init_mut();
        facts.metrics.light_present = (app.runtime.frontlight_present)();
        facts.metrics.has_warmth = u8::from(xp_panel_has_warmth());
        facts.metrics.screen_orientation = xp_panel_orientation();
        facts.metrics.switch_owns_night = u8::from(owner == Switch::Night);
        facts.metrics.switch_owns_touch = u8::from(owner == Switch::Touch);
        let mut scene = core::mem::zeroed::<ffi::SceneView>();
        let labels = Labels;
        if utility::build_scene(
            &s,
            facts,
            &mut Fonts(app.resources),
            &labels,
            &build,
            &mut feedback,
            &mut scene,
            utility::frontlight_view,
        ) == 0
        {
            return false;
        }
        // Like RustActivityAdapter, this sheet has no resident band presenter.
        #[cfg(feature = "band-only")]
        {
            false
        }
        #[cfg(not(feature = "band-only"))]
        {
            if !buffered::paint(app, &s, &scene) {
                return false;
            }
            self.model.with(|m| {
                m.gate.publish(true);
                m.state.publish(&s);
                m.feedback = feedback;
                m.hits = scene.interactions;
                m.count = scene.interaction_count as usize;
            });
            (app.resources.refresh)(scene.refresh);
            true
        }
    }
}

struct Labels;
impl utility::Texts for Labels {
    fn present(&self, h: u32) -> Result<bool, xp_ui::scene::Error> {
        Ok(matches!(
            h,
            utility::BRIGHT_LABEL
                | utility::BRIGHT_VALUE
                | utility::WARM_LABEL
                | utility::WARM_VALUE
                | utility::MINUS
                | utility::PLUS
        ))
    }
    fn height(&self, _: u32, _: i32, _: i16, _: u8, _: u8) -> Result<i16, xp_ui::scene::Error> {
        Err(xp_ui::scene::Error::Invalid)
    }
}

#[cfg(not(feature = "band-only"))]
mod buffered;
