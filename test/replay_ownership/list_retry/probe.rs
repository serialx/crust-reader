// SAFETY(unsafe_code): The host recorder borrows its single owner and plan only during each call.
// Two prepared styles on one face. Each admission can remove either style's tables.
// The test owns the font registry until list returns and the accepted plan is drawn.
#![allow(dead_code)]
extern crate self as xp_core;
use std::{cell::Cell, ptr};

pub mod font {
    pub mod loaded {
        pub struct Entry {
            pub id: usize,
        }
    }
}
pub mod sdfont {
    pub mod control {
        pub type Control<'a> = Tables;
        pub struct Tables(pub u8);
        pub struct Style {
            pub mini: Mini,
        }
        pub struct Mini {
            pub kern_left_entry_count: u16,
            pub ligature_pair_count: u32,
        }
        impl Tables {
            pub fn face(&self, id: usize) -> Option<&Self> {
                (id == 0).then_some(self)
            }
            pub fn parsed(&self) -> &Self {
                self
            }
            pub fn style(&self, index: usize) -> Option<Style> {
                (self.0 & (1 << index) != 0).then_some(Style {
                    mini: Mini {
                        kern_left_entry_count: 21,
                        ligature_pair_count: 5,
                    },
                })
            }
        }
    }
}
mod font_sd {
    use super::*;
    pub fn control(owner: &Owner) -> &mut sdfont::control::Tables {
        // This stub supplies a snapshot, just like reading the active style counts.
        unsafe { &mut *owner.tables.get() }
    }
}

#[derive(Debug, PartialEq)]
enum Refusal {
    Memory,
    Stale,
}
#[derive(Clone, Copy)]
enum ScreenPixels {
    Bound,
    Degraded,
    Resident,
    Reloaded,
    Failed,
}
use ScreenPixels::*;
const KERNING: u8 = 1;
struct Owner {
    builtin_ui: [font::loaded::Entry; 3],
    tables: std::cell::UnsafeCell<sdfont::control::Tables>,
    admissions: [(ScreenPixels, u8); 2],
    binds: Cell<usize>,
    epoch: Cell<u32>,
    events: Cell<String>,
    fault: Fault,
}
#[derive(Clone, Copy, PartialEq)]
enum Fault {
    None,
    NotReady,
    Drift,
    Pin,
}
impl Owner {
    fn event(&self, event: char) {
        let mut events = self.events.take();
        events.push(event);
        self.events.set(events);
    }
}
struct Glyphs {
    orientation: u8,
    clip: u8,
}
struct Target<'a> {
    glyphs: Glyphs,
    fonts: &'a Owner,
}
struct SceneView;
struct Recorder(*const Owner);
struct Files;
impl Files {
    fn begin(_: &Owner) -> Self {
        Files
    }
}
struct Plan {
    owner: *const Owner,
    usable: bool,
}
struct Recorded {
    plan: Box<Plan>,
    generation: u32,
    partial: bool,
}
fn generation(owner: &Owner) -> u32 {
    owner.epoch.get()
}
fn create(_: &Glyphs, _: usize) -> Option<Box<Plan>> {
    Some(Box::new(Plan {
        owner: ptr::null(),
        usable: false,
    }))
}
fn xp_font_screen_scan_pixels(owner: &Owner) -> bool {
    owner.event('S');
    true
}
fn xp_font_screen_pin_resident(owner: &Owner) -> bool {
    owner.event('P');
    owner.fault != Fault::Pin
}
fn xp_font_screen_end(owner: &Owner) -> bool {
    owner.event('E');
    true
}
mod plan {
    use super::*;
    pub unsafe fn xp_ui_plan_scene(
        raw: *mut Plan,
        _: &SceneView,
        _: u8,
        _: u8,
        recorder: &Recorder,
        _: Option<&mut bool>,
    ) -> bool {
        let owner = &*recorder.0;
        owner.event('R');
        (*raw).owner = recorder.0;
        (*raw).usable =
            owner.binds.get() > 0 && matches!(owner.admissions[owner.binds.get() - 1].0, Reloaded);
        true
    }
    pub unsafe fn xp_ui_plan_ready(plan: &Plan) -> bool {
        let owner = &*plan.owner;
        owner.event('V');
        if owner.fault == Fault::Drift {
            owner.epoch.set(owner.epoch.get() + 1);
        }
        owner.fault != Fault::NotReady
    }
}
unsafe fn xp_font_screen_load_pixels(owner: &Owner, mode: u8, plan: *mut Plan) -> ScreenPixels {
    assert_eq!(mode, KERNING);
    owner.event('B');
    let i = owner.binds.get();
    let (admission, tables) = owner.admissions[i];
    owner.binds.set(i + 1);
    font_sd::control(owner).0 = tables;
    owner.epoch.set(owner.epoch.get() + 1);
    (*plan).usable = matches!(admission, Bound | Degraded);
    admission
}
mod app {
    use super::*;
    include!("record.rs");

    // S scan, R record, B bind, P pin, E end pin, V verify, T transfer.
    // Only a returned plan can reach the panel. An unbound or stale one must never get there.
    pub(super) fn run(
        steps: [(ScreenPixels, u8); 2],
        fault: Fault,
        events: &str,
        expected: Result<bool, Refusal>,
    ) {
        let owner = Owner {
            builtin_ui: std::array::from_fn(|id| font::loaded::Entry { id }),
            tables: std::cell::UnsafeCell::new(sdfont::control::Tables(3)),
            admissions: steps,
            binds: Cell::new(0),
            epoch: Cell::new(0),
            events: Cell::default(),
            fault,
        };
        let page = Target {
            glyphs: Glyphs {
                orientation: 3,
                clip: 0,
            },
            fonts: &owner,
        };
        let result = unsafe { list(&page, &SceneView, &Recorder(&owner), 24576, |_| {}) };
        let displayed = result.map(|record| {
            assert!(record.plan.usable);
            assert_eq!(record.generation, generation(&owner));
            owner.event('T');
            record.partial
        });
        assert_eq!(displayed, expected);
        assert_eq!(owner.events.take(), events);
    }
}
use app::run;

const DROP_A: (ScreenPixels, u8) = (Bound, 2);
const DROP_BOTH: (ScreenPixels, u8) = (Bound, 0);
const RELOAD: (ScreenPixels, u8) = (Reloaded, 0);

#[test]
fn stable() {
    run([(Bound, 3), DROP_A], Fault::None, "SRBVT", Ok(false));
}
#[test]
fn drop_a_only() {
    run([DROP_A, DROP_A], Fault::None, "SRBSRBVT", Ok(false));
}
#[test]
fn drop_a_then_b() {
    run([DROP_A, DROP_BOTH], Fault::None, "SRBSRBVT", Ok(false));
}
#[test]
fn drop_both_at_once() {
    run([DROP_BOTH, DROP_BOTH], Fault::None, "SRBSRBVT", Ok(false));
}
#[test]
fn reload_pins_instead_of_binding_again() {
    run([RELOAD, DROP_BOTH], Fault::None, "SRBPREVT", Ok(false));
}
#[test]
fn drop_then_reload() {
    run([DROP_A, RELOAD], Fault::None, "SRBSRBPREVT", Ok(false));
}
#[test]
fn drop_then_fail() {
    run(
        [DROP_A, (Failed, 0)],
        Fault::None,
        "SRBSRB",
        Err(Refusal::Memory),
    );
}
#[test]
fn drop_then_degrade() {
    run([DROP_A, (Degraded, 0)], Fault::None, "SRBSRBVT", Ok(true));
}
#[test]
fn invalid_plan() {
    run(
        [DROP_A, DROP_A],
        Fault::NotReady,
        "SRBSRBV",
        Err(Refusal::Memory),
    );
}
#[test]
fn generation_drift() {
    run(
        [DROP_A, DROP_A],
        Fault::Drift,
        "SRBSRBV",
        Err(Refusal::Stale),
    );
}
#[test]
fn failed_pin() {
    run([RELOAD, DROP_A], Fault::Pin, "SRBP", Err(Refusal::Memory));
}
