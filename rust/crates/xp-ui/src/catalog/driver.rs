#![forbid(unsafe_code)]
//! Catalog policy while the host holds the model lock. The adapter samples
//! mapped input and delivers the returned effect only after dropping the lock.
use super::{hits::Hits, state::*};
use crate::{
    model::{EffectKind, Input, ListState, BACK, TOUCH_RELEASED},
    runtime::{Publication, SceneGate},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Feedback {
    None,
    Tap,
    LongTouch,
    LongConfirm,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Action {
    None,
    Back,
    Activate,
    Scroll,
    Search = SEARCH,
    Retry = RETRY,
    Page = PAGE,
    CancelTransfer = CANCEL_TRANSFER,
    Complete = COMPLETE,
    Redraw = REDRAW,
    PollAuth = POLL_AUTH,
    Uninstall = UNINSTALL,
    HubOption = HUB_OPTION,
}

pub struct Delivery {
    pub action: Action,
    pub value: i32,
    pub invalidate: bool,
    pub feedback: Feedback,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Facts {
    pub count: u16,
    pub search: u8,
    pub pages: u8,
}

pub enum Event {
    Frame(Input),
    LongTouch(i16, i16),
    Rejected(Input),
}

// Probing the SDK consumes a long press. Never probe for a popup or
// status screen, even when the underlying list still has published hits.
pub fn long_touch(state: &State) -> bool {
    state.kind == PLUGINS
        && state.popup == 0
        && matches!(state.mode, PLUGIN_PICKER | LIST_PICKER | BROWSING)
}

fn current(state: &State, painted: &State) -> bool {
    state.kind == painted.kind && state.mode == painted.mode && state.popup == painted.popup
}

pub fn publish(
    state: &mut State,
    gate: &mut SceneGate,
    painted: &State,
    next: &ListState,
) -> Publication {
    let result = gate.publish(current(state, painted));
    if result == Publication::Current {
        state.list.publish(next, painted.list.pending_scroll);
    }
    result
}

pub fn reject(state: &mut State, gate: &mut SceneGate, wait_for_input: bool) {
    if wait_for_input {
        gate.reject_until_input();
    } else {
        gate.reject();
    }
    state.list.active = -1;
    state.list.pending_scroll = 0;
    state.list.last_repeat = 0;
    state.search_pending = 0;
    state.long_press = 0;
}

pub fn update(
    state: &mut State,
    gate: &SceneGate,
    hits: Option<&Hits>,
    event: Event,
    facts: Facts,
) -> Delivery {
    let ignored = Delivery {
        action: Action::None,
        value: 0,
        invalidate: false,
        feedback: Feedback::None,
    };
    let mut input = match event {
        Event::Rejected(i) if i.released & BACK != 0 => Input {
            released: BACK,
            ..Input::default()
        },
        Event::Rejected(_) => return ignored,
        _ if gate.failed() => return ignored,
        Event::LongTouch(x, y) => Input {
            touch_x: x,
            touch_y: y,
            touch_flags: TOUCH_RELEASED,
            ..Input::default()
        },
        Event::Frame(i) => i,
    };
    let long = matches!(event, Event::LongTouch(..));
    let popup = state.popup != 0;
    input.action = 0;
    if input.touch_flags != 0 {
        if let Some(hits) = hits {
            if let Some(hit) = hits.hit(input.touch_x, input.touch_y) {
                input.value = hit.value;
                if !long {
                    input.action = hit.action;
                } else if hit.action == 1 && !popup {
                    input.action = u32::from(UNINSTALL);
                }
            }
        } else if popup {
            input.touch_flags = 0;
        }
        if long && input.action == 0 {
            input.touch_flags = 0;
        }
    }
    let effect = state.update(input, facts.count, facts.search != 0, facts.pages);
    let action = match effect.kind {
        n if n == EffectKind::Cancel as u8 => Action::Back,
        n if n == EffectKind::Activate as u8 => Action::Activate,
        n if n == EffectKind::Scroll as u8 => Action::Scroll,
        SEARCH => Action::Search,
        RETRY => Action::Retry,
        PAGE => Action::Page,
        CANCEL_TRANSFER => Action::CancelTransfer,
        COMPLETE => Action::Complete,
        REDRAW => Action::Redraw,
        POLL_AUTH => Action::PollAuth,
        UNINSTALL => Action::Uninstall,
        HUB_OPTION => Action::HubOption,
        _ => Action::None,
    };
    let released = input.touch_flags & TOUCH_RELEASED != 0;
    let activated = input.action != 0
        && matches!(
            action,
            Action::Activate
                | Action::Search
                | Action::Page
                | Action::CancelTransfer
                | Action::Uninstall
                | Action::HubOption
        );
    let dismissed = popup && state.popup == 0 && effect.invalidate != 0;
    let feedback = match (released && (activated || dismissed), action) {
        (true, Action::Uninstall) => Feedback::LongTouch,
        (true, _) => Feedback::Tap,
        (false, Action::Uninstall) => Feedback::LongConfirm,
        (false, _) => Feedback::None,
    };
    Delivery {
        action,
        value: effect.value,
        invalidate: effect.invalidate != 0,
        feedback,
    }
}
