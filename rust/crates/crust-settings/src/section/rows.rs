#![forbid(unsafe_code)]
//! Project this board’s settings in display order.
use super::*;
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Group {
    Root,
    Power,
    Front,
    Side,
    Touch,
}

pub use crate::store::schema::{Control, Descriptor};
impl Control {
    fn belongs(self, group: Group) -> bool {
        match self {
            Self::Other => group == Group::Root,
            Self::Power => group == Group::Power,
            Self::Front | Self::LongPressMenu => group == Group::Front,
            Self::Side => group == Group::Side,
            Self::Touch => group == Group::Touch,
            Self::LongPress => matches!(group, Group::Front | Group::Side),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Entry {
    Setting(usize),
    Group(Group),
    Action(u8),
    UiFont,
    RebuildLibrary,
    Calibrate,
}

#[derive(Default)]
pub struct Device {
    pub caps: u8,
    pub touch: bool,
    pub calibrate: bool,
}

impl Visit {
    /// `all` has each setting of the board with its index.
    pub fn project(
        &self,
        all: impl Iterator<Item = (usize, Descriptor)> + Clone,
        device: &Device,
        mut add: impl FnMut(Entry),
    ) {
        let section = self.section as u8;
        let visible = |d: &Descriptor| {
            state::section(d.category, d.field) == section
                && state::visible(d.category, d.field, d.text.into(), device.caps, 0)
        };
        let controls = self.section == Section::Controls;
        for i in 0..=u8::MAX {
            match state::extra(section, device.caps, i) {
                ACTION_NONE => break,
                ACTION_HOME_BUTTON if self.group != Group::Root => continue,
                SHARED_ROWS => {}
                action => {
                    add(Entry::Action(action));
                    continue;
                }
            }
            if controls {
                let remap = device.caps & 16 == 0;
                if self.group == Group::Root {
                    for group in [Group::Power, Group::Front, Group::Side, Group::Touch] {
                        if group == Group::Front && device.touch {
                            continue;
                        }
                        if (group == Group::Front && remap)
                            || all
                                .clone()
                                .any(|(_, d)| visible(&d) && d.control.belongs(group))
                        {
                            add(Entry::Group(group));
                        }
                    }
                } else if self.group == Group::Front && remap {
                    add(Entry::Action(ACTION_REMAP_FRONT_BUTTONS));
                }
            }
            // Front ends with page-turn long press, then the menu function.
            let mut tail = [None; 2];
            for (index, d) in all.clone() {
                if !visible(&d) || controls && !d.control.belongs(self.group) {
                    continue;
                }
                if self.group == Group::Front {
                    match d.control {
                        Control::LongPress => {
                            tail[0] = Some(index);
                            continue;
                        }
                        Control::LongPressMenu => {
                            tail[1] = Some(index);
                            continue;
                        }
                        _ => {}
                    }
                }
                add(Entry::Setting(index));
                if d.theme && self.section == Section::Display {
                    add(Entry::UiFont);
                }
            }
            for index in tail.into_iter().flatten() {
                add(Entry::Setting(index));
            }
        }
        if self.section == Section::Display && device.calibrate {
            add(Entry::Calibrate);
        }
        if self.section == Section::Library {
            add(Entry::RebuildLibrary);
        }
    }
}
