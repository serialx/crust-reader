#![deny(unsafe_code)]
//! A section visit owns edits on the loop task. Navigation is shared through
//! the model lock. Rows and command storage belong to the render lock.
use super::{
    actions, hits,
    protocol::*,
    root::Section,
    state::{self, QuickResume},
};
use crate::{
    model::{EffectKind, Input, ListState, BACK, TOUCH_RELEASED},
    runtime::{Publication, SceneGate},
};

pub mod rows;
use rows::Group;
#[cfg(all(test, not(target_os = "none")))]
mod tests;

pub struct Visit {
    pub section: Section,
    pub group: Group,

    quick: QuickResume,
    pending: Option<Pending>,
}

pub struct Navigation {
    pub state: ListState,
    pub hits: Option<hits::Layout>,
    pub gate: SceneGate,
}

#[derive(Debug, PartialEq, Eq)]
pub enum InputResult {
    Idle,
    Repaint,
    Back,
    Activate { index: u16, haptic: bool },
}

impl Default for Navigation {
    fn default() -> Self {
        Self {
            state: ListState::new(0),
            hits: None,
            gate: SceneGate::default(),
        }
    }
}

impl Navigation {
    pub fn accepts(&self, index: u16) -> bool {
        !self.gate.failed() && self.state.selected == i32::from(index)
    }
    pub fn publish(&mut self, next: &ListState, pending: i32, hits: hits::Layout) -> Publication {
        let status = self
            .gate
            .publish(self.state.navigation_revision == next.navigation_revision);
        self.hits = match status {
            Publication::Current => {
                self.state.publish(next, pending);
                Some(hits)
            }
            Publication::Stale => None,
        };
        status
    }

    pub fn reset_ui(&mut self) {
        self.hits = None;
        self.state.navigation_revision = self.state.navigation_revision.wrapping_add(1);
    }

    pub fn input(&mut self, mut input: Input, count: u16) -> InputResult {
        let admission = self.gate.input(&input);
        if admission.consume {
            return if self.gate.failed() && input.released & BACK != 0 {
                InputResult::Back
            } else if admission.retry {
                InputResult::Repaint
            } else {
                InputResult::Idle
            };
        }
        if !self.state.interest(input.now_ms).due(&input) {
            return InputResult::Idle;
        }
        if input.touch_flags != 0 {
            input.action = 0;
            if let Some(hit) = self
                .hits
                .as_ref()
                .and_then(|h| h.hit(input.touch_x, input.touch_y))
            {
                input.action = hit.action;
                input.value = hit.value;
            }
        }
        let effect = self.state.update(input, count.into(), true);
        if effect.kind == EffectKind::Cancel as u8 {
            return InputResult::Back;
        }
        if effect.kind == EffectKind::Activate as u8 {
            self.select(effect.value, count);
            return InputResult::Activate {
                index: effect.value as u16,
                haptic: input.action != 0 && input.touch_flags & TOUCH_RELEASED != 0,
            };
        }
        if effect.invalidate != 0 {
            InputResult::Repaint
        } else {
            InputResult::Idle
        }
    }

    pub fn select(&mut self, index: i32, count: u16) {
        self.state.selected = index.clamp(0, (i32::from(count) - 1).max(0));
        self.state.follow = 1;
        self.state.navigation_revision = self.state.navigation_revision.wrapping_add(1);
    }

    pub fn reject(&mut self, resident: bool) {
        if resident {
            self.gate.reject_until_input()
        } else {
            self.gate.reject()
        }
        self.reset_ui();
        self.state.active = -1;
        self.state.pending_scroll = 0;
        self.state.last_repeat = 0;
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Field {
    Ordinary,
    SleepScreen,
    ResumeTimeout,
    Dictionary,
    Theme,
}

#[derive(Clone, Copy)]
pub enum Row {
    Toggle(u8),
    Choice(Field, u8, usize),
    Range {
        value: u8,
        min: u8,
        max: u8,
        step: u8,
    },
    Action(u8),
    Group(Group),
    Plugins(bool),
    UiFont,
    RebuildLibrary,
    Interval,
    ReadOnly,
}

#[derive(Clone, Copy)]
enum Pending {
    Picker {
        row: u16,
        field: Field,
        count: usize,
    },
    Child(u8),
    Group,
    Plugins,
    UiFont,
    Interval,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Action {
    None,
    Picker(u8),
    Child(u8),
    Group(Group),
    UiFont,
    Interval,
    RebuildLibrary,
    Changed,
    FontFailed,
}

#[derive(Clone, Copy, Default)]
pub enum FontResult {
    Unchanged,
    Failed,
    Reloaded,
    #[default]
    Changed,
}

// The native descriptors may be replaced during rebuild. Only the row number
// and write policy survive a picker, never a borrowed string or field address.
pub trait Edits {
    fn reset_ui(&mut self);
    fn select(&mut self, row: i32, count: u16);
    fn reset_home_input(&mut self);
    fn set(&mut self, row: u16, field: Field, value: u8);
    fn dictionary(&mut self, folder: &[u8]);
    fn sleep(&self) -> (u8, bool);
    fn timeout(&mut self, value: u8);
    fn save(&mut self);
    fn rebuild(&mut self) -> u16;
    fn change_theme(&mut self);
    fn interval(&mut self, minutes: u8);
    fn plugins(&mut self, enabled: bool);
    fn subscriptions(&mut self);
    // The host owns the render lock and rolls back the active font on failure.
    fn apply_font(&mut self, family: &[u8]) -> FontResult;
    fn network_returned(&mut self);
}

impl Visit {
    pub fn new(raw: u8, group: Group) -> Option<Self> {
        let section = Section::from_byte(raw)?;
        if section != Section::Controls && group != Group::Root {
            return None;
        }
        Some(Self {
            section,
            group,
            quick: QuickResume {
                preserve: 0,
                automatic: 0,
            },
            pending: None,
        })
    }

    pub fn enter(&mut self, edits: &mut impl Edits) {
        let (timeout, screen) = edits.sleep();
        self.quick.preserve = u8::from(timeout == 1);
        edits.timeout(self.quick.sync(timeout, screen, true, false));
        edits.rebuild();
    }

    pub fn waiting(&self) -> bool {
        self.pending.is_some()
    }

    pub fn activate(
        &mut self,
        index: u16,
        row: Option<Row>,
        edits: &mut impl Edits,
        folder: Option<&[u8]>,
    ) -> Action {
        if self.pending.is_some() {
            return Action::None;
        }
        edits.reset_home_input();
        let Some(row) = row else {
            return Action::None;
        };
        let (field, count, edit) = match row {
            Row::Toggle(v) => (Field::Ordinary, 0, state::setting_edit(0, v, 0, 0, 0, 0)),
            Row::Choice(field, v, n) => (field, n, state::setting_edit(1, v, n as u8, 0, 0, 0)),
            Row::Range {
                value,
                min,
                max,
                step,
            } => (
                Field::Ordinary,
                0,
                state::setting_edit(3, value, 0, min, max, step),
            ),
            Row::Group(group)
                if self.section == Section::Controls
                    && self.group == Group::Root
                    && group != Group::Root =>
            {
                self.pending = Some(Pending::Group);
                return Action::Group(group);
            }
            Row::Plugins(enabled) => {
                self.pending = Some(Pending::Plugins);
                return Action::Picker(u8::from(!enabled));
            }
            Row::UiFont => {
                self.pending = Some(Pending::UiFont);
                return Action::UiFont;
            }
            Row::RebuildLibrary => return Action::RebuildLibrary,
            Row::Action(action @ ACTION_REMAP_FRONT_BUTTONS..=ACTION_ABOUT)
                if action != ACTION_PLUGINS =>
            {
                self.pending = Some(Pending::Child(action));
                return Action::Child(action);
            }
            Row::Interval => {
                self.pending = Some(Pending::Interval);
                return Action::Interval;
            }
            Row::ReadOnly | Row::Action(_) | Row::Group(_) => return Action::None,
        };
        match edit.kind {
            POPUP => {
                self.pending = Some(Pending::Picker {
                    row: index,
                    field,
                    count,
                });
                Action::Picker(edit.value as u8)
            }
            SAVE_VALUE => self.commit(index, field, edit.value as u8, folder, false, edits),
            _ => Action::None,
        }
    }

    fn commit(
        &mut self,
        row: u16,
        field: Field,
        value: u8,
        folder: Option<&[u8]>,
        popup: bool,
        edits: &mut impl Edits,
    ) -> Action {
        if field == Field::Dictionary {
            let pick = actions::edit(actions::PICK_DICTIONARY, value.into(), 0);
            if pick.value == 0 {
                edits.dictionary(&[]);
            } else if let Some(name) = folder {
                edits.dictionary(name);
            } else {
                return Action::None;
            }
        } else {
            edits.set(row, field, value);
        }
        let (timeout, screen) = edits.sleep();
        edits.timeout(self.quick.sync(
            timeout,
            screen,
            field == Field::SleepScreen,
            field == Field::ResumeTimeout,
        ));
        edits.save();
        let count = edits.rebuild();
        if field == Field::Theme {
            edits.change_theme();
            edits.reset_ui();
        }
        if !popup {
            edits.select(row.into(), count);
        }
        Action::Changed
    }

    pub fn confirm(
        &mut self,
        choice: Option<usize>,
        folder: Option<&[u8]>,
        edits: &mut impl Edits,
    ) -> Action {
        match self.pending {
            Some(Pending::Picker { row, field, count }) => {
                self.pending = None;
                match choice {
                    Some(value) if value < count => {
                        self.commit(row, field, value as u8, folder, true, edits)
                    }
                    _ => Action::None,
                }
            }
            Some(Pending::Plugins) => {
                self.pending = None;
                let Some(selected @ 0..=1) = choice else {
                    return Action::None;
                };
                edits.plugins(selected == 0);
                edits.save();
                edits.subscriptions();
                edits.rebuild();
                Action::Changed
            }
            Some(Pending::UiFont) => {
                self.pending = None;
                let family = match (choice, folder) {
                    (Some(0), _) => &[][..],
                    (Some(_), Some(name)) => name,
                    _ => return Action::None,
                };
                let applied = edits.apply_font(family);
                if matches!(applied, FontResult::Unchanged) {
                    return Action::None;
                }
                edits.reset_ui();
                if matches!(applied, FontResult::Failed) {
                    return Action::FontFailed;
                }
                if matches!(applied, FontResult::Changed) {
                    edits.save();
                }
                edits.rebuild();
                Action::Changed
            }
            _ => Action::None,
        }
    }

    // Allocation failure or rejected push is not a child cancellation.
    pub fn launch_failed(&mut self) {
        self.pending = None;
    }

    pub fn returned(&mut self, minutes: Option<u8>, edits: &mut impl Edits) {
        match self.pending {
            Some(Pending::Child(action)) => {
                self.pending = None;
                let result = actions::edit(actions::CHILD_RETURN, action.into(), 0);
                if result.kind == COMMIT
                    || matches!(
                        action,
                        ACTION_DOWNLOAD_FONTS
                            | ACTION_REMAP_FRONT_BUTTONS
                            | ACTION_KOREADER_SYNC
                            | ACTION_OPDS_BROWSER
                            | ACTION_NETWORK
                            | ACTION_BLUETOOTH
                            | ACTION_CLEAR_CACHE
                            | ACTION_CHECK_FOR_UPDATES
                            | ACTION_SD_FIRMWARE_UPDATE
                    )
                {
                    edits.save();
                }
                if action == ACTION_NETWORK {
                    edits.network_returned();
                }
                if result.invalidate != 0
                    || matches!(action, ACTION_DOWNLOAD_FONTS | ACTION_TEXT_SETTINGS)
                {
                    edits.rebuild();
                }
            }
            Some(Pending::Group) => {
                self.pending = None;
            }
            Some(Pending::Interval) => {
                self.pending = None;
                if let Some(value) = minutes {
                    edits.interval(value);
                    edits.save();
                }
            }
            _ => {}
        }
    }
}
