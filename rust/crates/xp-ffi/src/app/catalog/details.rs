#![allow(unsafe_code)]
//! Shared Details child. The retained parent owns the acquisition target.
//! A missing confirmation reports a failed description launch.
use super::super::{abi, dialog, ActivityResult, App, Owner, Session};
use core::cell::Cell;
use xp_ui::{
    app::Transition,
    model::{Effect, EffectKind, Input},
};

// The view owns the utility model, pending layout and detached presentation.
// Its exit runs under the render lock before delivery to the parent.
pub trait View {
    fn enter(&self);
    fn update(&self, input: Input) -> Effect;
    fn description(&self) -> bool;
    fn render(&self, token: &mut abi::RenderToken) -> bool;
    fn exit(&self);
}

struct Child<V> {
    view: V,
    accepted: Cell<Option<bool>>,
}

#[cfg(test)]
pub fn push<V: View + 'static>(app: &App, view: V) -> bool {
    let Some(owner) = (unsafe {
        Owner::session(|out: *mut Child<V>| {
            (&raw mut (*out).view).write(view);
            (&raw mut (*out).accepted).write(Cell::new(Some(false)));
        })
    }) else {
        return false;
    };
    app.navigation.queue(Transition::Push(owner));
    true
}

pub fn cancelled(result: ActivityResult) -> Option<bool> {
    match result {
        ActivityResult::Dialog(Some(dialog::Result::Confirmed(_))) => Some(false),
        ActivityResult::Dialog(Some(dialog::Result::Cancelled)) => Some(true),
        _ => None,
    }
}

impl<V: View> Session for Child<V> {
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
        self.view.enter()
    }
    fn input(&self, app: &App, input: Input) {
        let effect = self.view.update(input);
        if effect.invalidate != 0 {
            app.request(false);
        }
        if effect.kind == EffectKind::Activate as u8 && effect.value == 2 {
            if !self.view.description() {
                self.failed_push();
            }
            return;
        }
        let accepted = effect.kind == EffectKind::Activate as u8;
        if accepted || effect.kind == EffectKind::Cancel as u8 {
            self.accepted.set(Some(accepted));
            app.input.borrow_mut().reset();
            app.navigation.queue(Transition::Pop);
        }
    }
    fn render(&self, token: &mut abi::RenderToken) -> bool {
        self.view.render(token)
    }
    fn exit(&self) {
        self.view.exit()
    }
    fn take_result(&self) -> ActivityResult {
        ActivityResult::Dialog(self.accepted.get().map(|accepted| {
            if accepted {
                dialog::Result::Confirmed(u8::MAX)
            } else {
                dialog::Result::Cancelled
            }
        }))
    }
    fn returned(&self, _: &App, _: ActivityResult) {}
    fn failed_push(&self) {
        // Pop through normal exit so the receipt is forgotten before the
        // parent reports the failed description launch (Dialog(None)).
        self.accepted.set(None);
        if let Some(app) = super::super::app() {
            app.input.borrow_mut().reset();
            app.navigation.queue(Transition::Pop);
        }
    }
}

#[cfg(not(feature = "app-test"))]
mod page;
#[cfg(not(feature = "app-test"))]
pub(super) use page::{create, Spec};

#[cfg(all(feature = "serial-control", not(feature = "app-test")))]
impl<V> crate::app::ControlScreen for Child<V> {
    fn control_screen(&self) -> crate::app::session_name::Screen {
        crate::app::session_name::Screen::Details
    }
}
