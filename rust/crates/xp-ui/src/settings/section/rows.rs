//! Project borrowed schema facts in display order without cloning descriptors.
use super::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Group {
    Root,
    Power,
    Front,
    Side,
    Touch,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Control {
    Other,
    Power,
    Front,
    Side,
    Touch,
    LongPress,
    LongPressMenu,
}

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

#[derive(Clone, Copy)]
pub(super) struct Descriptor {
    pub category: u8,
    pub field: u8,
    pub text: bool,
    pub control: Control,
    pub theme: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Entry {
    Setting(usize),
    Group(Group),
    Action(u8),
    UiFont,
    RebuildLibrary,
    Calibrate,
}

#[derive(Default)]
pub(super) struct Device {
    pub caps: u8,
    pub touch: bool,
    pub footnotes: bool,
    pub calibrate: bool,
}

impl<M: Memory> Visit<M> {
    pub(super) fn project(&self, all: &[Descriptor], device: Device, mut add: impl FnMut(Entry)) {
        let section = self.section as u8;
        let visible = |d: &Descriptor| {
            state::section(d.category, d.field) == section
                && state::visible(
                    d.category,
                    d.field,
                    d.text.into(),
                    device.caps,
                    device.footnotes.into(),
                )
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
                            || all.iter().any(|d| visible(d) && d.control.belongs(group))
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
            for (index, d) in all.iter().enumerate() {
                if !visible(d) || controls && !d.control.belongs(self.group) {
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
