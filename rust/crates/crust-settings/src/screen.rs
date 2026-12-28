#![forbid(unsafe_code)]
//! A screen describes the active visit. The application stack already owns
//! the payload. A transition is completed before the next input is sampled.
use crate::{clock, menu::Menu};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Screen {
    Root,
    Section,
    Menu(Menu),
    Buttons { remap: bool },
    Clock(clock::Screen),
    Text,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Return {
    Closed,
    SectionComplete,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Step {
    Paint,
    Back,
    Connect,
}

impl Screen {
    pub fn editor(menu: Option<Menu>) -> Self {
        menu.map_or(Self::Section, Self::Menu)
    }
    pub fn result(self) -> Return {
        match self {
            Self::Section | Self::Buttons { .. } => Return::SectionComplete,
            _ => Return::Closed,
        }
    }
    /// A failed child allocation backs out. Only a ready sync screen can
    /// request a network connection and it does so after publishing readiness.
    pub fn entered(self, ready: bool, connected: impl FnOnce() -> bool) -> Step {
        if !ready {
            return Step::Back;
        }
        if self == Self::Clock(clock::Screen::Sync) && !connected() {
            Step::Connect
        } else {
            Step::Paint
        }
    }
    pub fn clock_return(cancelled: bool) -> Step {
        if cancelled {
            Step::Back
        } else {
            Step::Paint
        }
    }
    pub fn failed_push(self) -> Step {
        if self == Self::Clock(clock::Screen::Sync) {
            Step::Back
        } else {
            Step::Paint
        }
    }
}

#[derive(Debug, Eq, PartialEq)]
pub enum Poll {
    Popup { dismissed: bool, repaint: bool },
    Waiting,
    Sample,
}
pub fn poll(consumed: bool, active: bool, changed: bool, waiting: impl FnOnce() -> bool) -> Poll {
    if consumed {
        Poll::Popup {
            dismissed: !active,
            repaint: changed,
        }
    } else if waiting() {
        Poll::Waiting
    } else {
        Poll::Sample
    }
}
