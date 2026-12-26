#![forbid(unsafe_code)]
#![deny(clippy::type_complexity)]

use core::{alloc::Layout, cell::Cell, ptr};

// This module is compiled only by the standalone production-App test harness.
// Its observer uses fixed TLS storage and never allocates inside the allocator.
#[derive(Clone, Copy)]
struct Ledger {
    watched: Option<Layout>,
    skip: usize,
    deny: usize,
    failures: usize,
    attempts: usize,
    allocations: usize,
    frees: usize,
    live: [*mut u8; 32],
    overflow: bool,
    // While nonzero, allocations are neither counted nor denied.
    paused: usize,
}
impl Ledger {
    const EMPTY: Self = Self {
        watched: None,
        skip: 0,
        deny: 0,
        failures: 0,
        attempts: 0,
        allocations: 0,
        frees: 0,
        live: [ptr::null_mut(); 32],
        overflow: false,
        paused: 0,
    };
}
std::thread_local! { static LEDGER: Cell<Ledger> = const { Cell::new(Ledger::EMPTY) }; }
fn update(f: impl FnOnce(&mut Ledger)) {
    let _ = LEDGER.try_with(|cell| {
        let mut ledger = cell.get();
        f(&mut ledger);
        cell.set(ledger);
    });
}
pub(super) fn denied(layout: Layout) -> bool {
    let mut denied = false;
    update(|l| {
        if l.paused > 0 {
            return;
        }
        if l.watched == Some(layout) {
            l.attempts += 1;
        }
        if l.skip > 0 {
            l.skip -= 1;
        } else if l.deny > 0 {
            l.deny -= 1;
            l.failures += 1;
            denied = true;
        }
    });
    denied
}
pub(super) fn allocated(p: *mut u8, layout: Layout) {
    update(|l| {
        if l.watched == Some(layout) && !p.is_null() {
            l.allocations += 1;
            if let Some(slot) = l.live.iter_mut().find(|slot| slot.is_null()) {
                *slot = p;
            } else {
                l.overflow = true;
            }
        }
    });
}
pub(super) fn deallocated(p: *mut u8) {
    update(|l| {
        if let Some(slot) = l.live.iter_mut().find(|slot| **slot == p) {
            *slot = ptr::null_mut();
            l.frees += 1;
        }
    });
}

pub(super) struct Probe;
impl Probe {
    pub(super) fn new(layout: Layout) -> Self {
        LEDGER.with(|cell| {
            assert!(cell.get().watched.is_none());
            cell.set(Ledger {
                watched: Some(layout),
                ..Ledger::EMPTY
            });
        });
        Self
    }
    pub(super) fn fail_next(&self) {
        self.fail_after(0, 1);
    }
    pub(super) fn fail_after(&self, skip: usize, deny: usize) {
        update(|l| {
            l.skip = skip;
            l.deny = deny
        });
    }
    pub(super) fn counts(&self) -> (usize, usize, usize, usize, usize) {
        LEDGER.with(|cell| {
            let l = cell.get();
            assert!(!l.overflow && l.deny == 0);
            (
                l.attempts,
                l.allocations,
                l.frees,
                l.live.iter().filter(|p| !p.is_null()).count(),
                l.failures,
            )
        })
    }
}
impl Drop for Probe {
    fn drop(&mut self) {
        LEDGER.with(|cell| {
            let l = cell.replace(Ledger::EMPTY);
            assert!(!l.overflow && l.deny == 0);
            assert!(
                l.live.iter().all(|p| p.is_null()),
                "watched allocation leaked"
            );
        });
    }
}

/// Fault injection over every allocation of this thread: let `skip` pass,
/// then deny one. `disarm` returns the allocations still to skip and
/// whether the denial happened.
pub(super) fn arm(skip: usize) {
    update(|l| {
        l.skip = skip;
        l.deny = 1;
        l.failures = 0;
    });
}
pub(super) fn disarm() -> (usize, bool) {
    let mut out = (0, false);
    update(|l| {
        out = (l.skip, l.failures != 0);
        l.skip = 0;
        l.deny = 0;
        l.failures = 0;
    });
    out
}
/// Neither count nor deny the allocations of a test double while it lives.
pub(super) struct Quiet;
pub(super) fn quiet() -> Quiet {
    update(|l| l.paused += 1);
    Quiet
}
impl Drop for Quiet {
    fn drop(&mut self) {
        update(|l| l.paused -= 1);
    }
}
