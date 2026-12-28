#![forbid(unsafe_code)]
//! Only physical front buttons are candidates for a mapping. Navigation
//! aliases do not count as held buttons while waiting for final release.

#[derive(Clone, Copy, Default)]
pub struct LayoutSelection {
    pub mask: u16,
    pub edited: u8,
}
impl LayoutSelection {
    pub fn locked(&self, index: u8) -> bool {
        let Some(bit) = 1u16.checked_shl(u32::from(index)) else {
            return false;
        };
        self.mask & bit != 0 && self.mask & !bit & 15 == 0
    }
    pub fn toggle(&mut self, index: u8) {
        if index >= 10 || self.locked(index) {
            return;
        }
        self.mask ^= 1u16 << index;
        self.edited = 1;
    }
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum Exit {
    #[default]
    None,
    Reset,
    Save,
    Back,
}

#[derive(Clone, Copy)]
pub struct Remap {
    pub error_until: u32,
    pub mapping: [u8; 4],
    pub step: u8,
    pub error: u8,
    exit: Exit,
}

impl Default for Remap {
    fn default() -> Self {
        Self {
            error_until: 0,
            mapping: [255; 4],
            step: 0,
            error: 0,
            exit: Exit::None,
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum Change {
    Idle,
    Repaint { haptic: bool },
    Back,
    Assign([u8; 4]),
}

#[derive(Clone, Copy)]
pub enum Choice {
    Remap(Remap),
    Layouts(LayoutSelection),
}

impl Choice {
    pub fn layouts(enabled: u16) -> Self {
        Self::Layouts(LayoutSelection {
            mask: enabled,
            edited: 0,
        })
    }
    pub fn save_on_exit(&self, stored: u16) -> Option<u16> {
        match self {
            Self::Layouts(s) if s.edited != 0 && s.mask != stored => Some(s.mask),
            _ => None,
        }
    }
}

pub struct Edges {
    pub up_released: bool,
    pub down_released: bool,
    pub held: bool,
    pub now_ms: u32,
}

impl Remap {
    pub fn input(&mut self, input: Edges, front: i32) -> Change {
        if matches!(self.exit, Exit::None | Exit::Save) {
            if input.up_released {
                self.exit = Exit::Reset;
            } else if input.down_released {
                self.exit = Exit::Back;
            }
        }
        if self.error_until > 0 && input.now_ms > self.error_until {
            self.error = 0;
            self.error_until = 0;
            return Change::Repaint { haptic: false };
        }
        match self.exit {
            Exit::None => {}
            _ if input.held => return Change::Idle,
            Exit::Back => return Change::Back,
            Exit::Save => return Change::Assign(self.mapping),
            Exit::Reset => return Change::Assign([0, 1, 2, 3]),
        }
        if !(0..4).contains(&front) || self.step >= 4 {
            return Change::Idle;
        }
        if self
            .mapping
            .iter()
            .enumerate()
            .any(|(i, &v)| v == front as u8 && i != usize::from(self.step))
        {
            self.error = 1;
            self.error_until = input.now_ms.wrapping_add(1500);
        } else {
            self.mapping[usize::from(self.step)] = front as u8;
            self.step += 1;
            if self.step == 4 {
                self.exit = Exit::Save;
            }
        }

        Change::Repaint { haptic: false }
    }
}

use crate::{
    store::values::{at, Field as Setting},
    Settings,
};
const FRONT_FIELDS: [Setting; 4] = [
    at::frontButtonBack,
    at::frontButtonConfirm,
    at::frontButtonLeft,
    at::frontButtonRight,
];

pub fn assign<'a>(mapping: [u8; 4], settings: impl Fn() -> Settings<'a>, save: impl FnOnce()) {
    for (dst, value) in FRONT_FIELDS.into_iter().zip(mapping) {
        settings().set(dst, value);
    }
    save();
}

pub fn commands(remap: bool) -> u16 {
    if remap {
        24
    } else {
        48
    }
}
