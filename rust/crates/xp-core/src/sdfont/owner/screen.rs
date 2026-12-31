#![forbid(unsafe_code)]
//! Replay can request one metric read before it returns to resident glyphs.
use super::FaceOwner;

#[repr(u8)]
#[derive(Clone, Copy, PartialEq, Eq)]
enum ScreenAccess {
    Normal,
    Resident,
    Measure,
}

// FaceOwner::reserve starts with zeroed storage (Normal, no miss).
#[repr(C)]
pub(super) struct Screen {
    access: ScreenAccess,
    pub(super) missed: bool,
}

impl FaceOwner<'_> {
    /// During simple-screen replay an SD miss may only consult resident coverage.
    pub fn screen_replay(&self) -> bool {
        self.screen().access != ScreenAccess::Normal
    }
    pub fn allow_metric_reads(&mut self) {
        self.screen_mut().access = ScreenAccess::Measure;
    }
    // A failed allocation must not retry for every character.
    pub fn take_metric_request(&mut self) -> bool {
        let screen = self.screen_mut();
        if screen.access != ScreenAccess::Measure {
            return false;
        }
        screen.access = ScreenAccess::Resident;
        true
    }
    pub fn set_screen_replay(&mut self, active: bool) -> bool {
        let screen = self.screen_mut();
        let valid = !screen.missed;
        screen.access = if active {
            ScreenAccess::Resident
        } else {
            ScreenAccess::Normal
        };
        screen.missed = false;
        valid
    }
}
