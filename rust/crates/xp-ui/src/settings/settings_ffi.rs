#![forbid(unsafe_code)]
//! List operations share no mutable state with the painter.
pub use super::view::prepare as view;
use super::{hits::Layout as Hits, view::Row};
pub use crate::updates::wire::Services;
use crate::{
    model::{Effect, Input, Interest, ListState},
    scene::{Error, Interaction},
};
use core::ffi::c_char;

#[repr(C)]
#[derive(Clone, Copy)]
pub struct DataRow {
    pub label: *const c_char,
    pub subtitle: *const c_char,
    pub value: *const c_char,
    pub icon: u32,
    pub toggle: u8,
    pub checked: u8,
    pub enabled: u8,
    pub reserved: u8,
}
impl Default for DataRow {
    fn default() -> Self {
        Self {
            label: core::ptr::null(),
            subtitle: core::ptr::null(),
            value: core::ptr::null(),
            icon: 0,
            toggle: 0,
            checked: 0,
            enabled: 1,
            reserved: 0,
        }
    }
}

impl DataRow {
    /// Project presence and handles only. The owner resolves text under its own loan.
    pub fn project(&self, index: u16) -> Result<Row, Error> {
        if self.label.is_null() {
            return Err(Error::Invalid);
        }
        let h = u32::from(index) * 4 + 1;
        Ok(Row {
            label: h,
            subtitle: if self.subtitle.is_null() { 0 } else { h + 1 },
            value: if self.value.is_null() { 0 } else { h + 2 },
            icon: if self.icon == 0 { 0 } else { h + 3 },
            toggle: self.toggle,
            checked: self.checked,
            enabled: self.enabled,
            reserved: 0,
        })
    }
}

pub fn init(state: &mut ListState, selected: i32) {
    *state = ListState::new(selected);
}
pub fn select(s: &mut ListState, selected: i32, count: u16) {
    s.selected = selected.clamp(0, (i32::from(count) - 1).max(0));
    s.follow = 1;
    s.navigation_revision = s.navigation_revision.wrapping_add(1);
}
pub fn interest(state: Option<&ListState>, now: u32) -> Interest {
    state.map_or(Interest::default(), |s| s.interest(now))
}
pub fn update(state: Option<&mut ListState>, input: Option<&Input>, count: u16) -> Effect {
    match (state, input) {
        (Some(s), Some(i)) => {
            if i.action == 2 {
                if i.value < 0 || i.value >= i32::from(count) {
                    return Effect::default();
                }
                s.selected = i.value;
                s.active = -1;
                Effect {
                    kind: 4,
                    value: i.value,
                    ..Effect::default()
                }
            } else {
                s.update(*i, i32::from(count), true)
            }
        }
        _ => Effect::default(),
    }
}
pub fn publish(state: &mut ListState, next: &ListState, scroll: i32) {
    state.publish(next, scroll)
}
pub fn hit(layout: &Hits, x: i16, y: i16) -> Option<Interaction> {
    layout.hit(x, y)
}

impl super::view::Prepared {
    pub fn scene(self, commands: *const crate::scene::Command) -> crate::ffi::SceneView {
        crate::ffi::SceneView {
            commands,
            text: core::ptr::null(),
            interactions: core::ptr::null(),
            generation: 1,
            command_count: self.command_count,
            text_len: 0,
            interaction_count: 0,
            refresh: self.refresh as u8,
            reserved: 0,
        }
    }
}
