#![allow(unsafe_code)]
//! Scene admission policy. Callers hold their model lock and own cancellation.
use crate::model::{Input, TOUCH_HELD, TOUCH_PRESSED};

#[cfg(all(feature = "host-publish-observer", not(target_os = "none")))]
mod observer {
    use core::sync::atomic::{AtomicUsize, Ordering};

    pub(super) static PUBLICATIONS: AtomicUsize = AtomicUsize::new(0);

    #[no_mangle]
    pub extern "C" fn xp_test_scene_publications() -> usize {
        PUBLICATIONS.load(Ordering::Relaxed)
    }
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct SceneGate {
    suppressed_buttons: u16,
    failed: u8,
    suppressed_contact: u8,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Publication {
    Current,
    Stale,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Admission {
    pub consume: bool,
    pub retry: bool,
}

// The native presenter may have exhausted its preparation attempts before any panel byte.
const WAIT_FOR_INPUT: u8 = 2;
const RETRY_QUEUED: u8 = 3;

impl SceneGate {
    pub fn failed(&self) -> bool {
        self.failed != 0
    }

    pub fn retry_queued(&self) -> bool {
        self.failed == RETRY_QUEUED
    }

    pub fn needs_input(&self) -> bool {
        self.failed() || self.suppressed_buttons != 0 || self.suppressed_contact != 0
    }

    pub fn reject(&mut self) {
        self.failed = 1;
        // Paint may recover before input observes rejection.
        self.suppressed_buttons = u16::MAX;
        self.suppressed_contact = 1;
    }

    pub fn reject_until_input(&mut self) {
        self.reject();
        self.failed = WAIT_FOR_INPUT;
    }

    pub fn publish(&mut self, current: bool) -> Publication {
        if !current {
            return Publication::Stale;
        }
        self.failed = 0;
        #[cfg(all(feature = "host-publish-observer", not(target_os = "none")))]
        observer::PUBLICATIONS.fetch_add(1, core::sync::atomic::Ordering::Relaxed);
        Publication::Current
    }

    pub fn input(&mut self, input: &Input) -> Admission {
        let failed = self.failed();
        let retry = match self.failed {
            WAIT_FOR_INPUT => {
                let pressed = input.pressed & !u32::from(self.suppressed_buttons) != 0
                    || input.touch_flags & TOUCH_PRESSED != 0 && self.suppressed_contact == 0;
                if pressed {
                    self.failed = RETRY_QUEUED;
                }
                pressed
            }
            RETRY_QUEUED => false,
            _ => failed,
        };
        let consume = failed
            || u32::from(self.suppressed_buttons) & (input.pressed | input.released | input.held)
                != 0
            || self.suppressed_contact != 0 && (input.touch_flags != 0 || input.swipe != 0);
        let contact = input.touch_flags & (TOUCH_PRESSED | TOUCH_HELD) != 0;
        if failed {
            self.suppressed_buttons |= input.held as u16;
            self.suppressed_contact |= u8::from(contact);
        }
        self.suppressed_buttons &= input.held as u16;
        if !contact {
            self.suppressed_contact = 0;
        }
        Admission { consume, retry }
    }
}

/// List scratch only; allocation and release order belong to the caller.
pub fn next_capacity(current: u16, minimum: u16, step: u16, limit: u16) -> Option<u16> {
    if step == 0 || limit == 0 || limit > 128 || current >= limit || minimum > limit {
        return None;
    }
    Some(current.checked_add(step)?.min(limit).max(minimum))
}

const _: () = {
    assert!(core::mem::size_of::<SceneGate>() == 4);
    assert!(core::mem::align_of::<SceneGate>() == 2);
    assert!(core::mem::offset_of!(SceneGate, failed) == 2);
    assert!(core::mem::offset_of!(SceneGate, suppressed_contact) == 3);
};
