#![forbid(unsafe_code)]
//! A visit retains only the identity of its pending child or picker. The
//! loop supplies the selected name for the duration of the completion.
use crate::{
    ids::*,
    state::{self, QuickResume},
};
pub mod rows;
use rows::Group;
#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Section {
    General,
    Display,
    Reader,
    Controls,
    Library,
    Network,
}
impl Section {
    pub fn from_byte(value: u8) -> Option<Self> {
        Some(match value {
            0 => Self::General,
            1 => Self::Display,
            2 => Self::Reader,
            3 => Self::Controls,
            4 => Self::Library,
            5 => Self::Network,
            _ => return None,
        })
    }
}
pub struct Visit {
    pub section: Section,
    pub group: Group,

    quick: QuickResume,
    pending: Option<Pending>,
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
        let (field, value) = match row {
            Row::Toggle(v) => (Field::Ordinary, u8::from(v == 0)),
            // The original picker counts choices in a byte. Keep the full
            // count for validating the eventual result.
            Row::Choice(field, v, count) => match count as u8 {
                0 => return Action::None,
                n @ 1..=2 => (field, ((u16::from(v) + 1) % u16::from(n)) as u8),
                _ => {
                    self.pending = Some(Pending::Picker {
                        row: index,
                        field,
                        count,
                    });
                    return Action::Picker(v);
                }
            },
            Row::Range {
                value,
                min,
                max,
                step,
            } => {
                let next = i16::from(value as i8) + i16::from(step);
                (
                    Field::Ordinary,
                    if next > i16::from(max) {
                        min
                    } else {
                        next as u8
                    },
                )
            }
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
        self.commit(index, field, value, folder, false, edits)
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
            if value == 0 {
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
                if matches!(
                    action,
                    ACTION_LANGUAGE
                        | ACTION_CLOCK_SETTINGS
                        | ACTION_CUSTOMISE_STATUS_BAR
                        | ACTION_DOWNLOAD_FONTS
                        | ACTION_REMAP_FRONT_BUTTONS
                        | ACTION_KOREADER_SYNC
                        | ACTION_OPDS_BROWSER
                        | ACTION_NETWORK
                        | ACTION_BLUETOOTH
                        | ACTION_CLEAR_CACHE
                        | ACTION_CHECK_FOR_UPDATES
                        | ACTION_SD_FIRMWARE_UPDATE
                ) {
                    edits.save();
                }
                if action == ACTION_NETWORK {
                    edits.network_returned();
                }
                if matches!(
                    action,
                    ACTION_LANGUAGE | ACTION_DOWNLOAD_FONTS | ACTION_TEXT_SETTINGS
                ) {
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
