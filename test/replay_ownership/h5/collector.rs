#![no_std]
//! Host prototype of ListBandPresentation collection and font admission.
//! The frame owns the strip, plan and services. No Rust frame borrow spans a callback.
#[path = "../h4/loans.rs"]
pub mod loans;
#[path = "../../../rust/crates/xp-ui/src/scene.rs"]
pub mod scene;

use core::ffi::c_void;
use loans::{Detached, Loan};
use scene::{Command, Kind, Rect};

const LIMIT: usize = 24 * 1024;
const PIXELS_KERNING: u8 = 1;

// XpScreenPixels is an open byte at the host boundary.
const RESIDENT: u8 = 1;
const RELOADED: u8 = 2;
const BOUND: u8 = 3;
const DEGRADED: u8 = 4;

pub fn slot_bytes(capacity: u8) -> usize {
    if capacity == 0 {
        return 0;
    }
    // Heap header, array cookie and one pointer per slot, including empty slots.
    8 + size_of::<usize>() + size_of::<Frame>() * usize::from(capacity)
}

#[repr(C)]
pub struct Target {
    width: i32,
    height: i32,
    stride: i32,
    plane: u8,
    strip: u8,
    scanning: u8,
    band: bool,
    inverted: bool,
    allow_inversion: bool,
    raster: bool,
}

pub struct List<'a> {
    commands: &'a [Command],
}

impl<'a> List<'a> {
    pub fn collect(commands: &'a [Command], t: &Target, panel: [i32; 3]) -> Option<Self> {
        let first = commands.first()?;
        if !t.band
            || (t.inverted && !t.allow_inversion)
            || (!t.raster && first.kind != Kind::Clear as u8)
            || [t.width, t.height, t.stride] != panel
            || t.plane != 0
            || t.strip != 0
            || t.scanning != 0
        {
            return None;
        }
        Some(Self { commands })
    }

    pub fn resource(&self, id: u32) -> Option<&Command> {
        self.commands.iter().find(|c| {
            c.resource == id
                && matches!(
                    Kind::from_byte(c.kind),
                    Some(Kind::Page | Kind::Bitmap | Kind::TextHandle)
                )
        })
    }

    /// Record again with pinned fonts if loading an independent face changed metrics.
    ///
    /// # Safety
    /// The host frame must own scratch and reference this scene. Keep its bindings
    /// and prepared underlay live through recording and the first strip check.
    pub unsafe fn record(&self, frame: Frame, parent: Option<&Loan>, existing: usize) -> bool {
        let used = parent.map_or(0, Loan::plan_bytes).saturating_add(existing);
        if used >= LIMIT {
            return false;
        }
        let _metrics = Metrics(h5_begin());
        let standalone = self.commands[0].kind == Kind::Clear as u8;
        for pass in [Pass::Scan, Pass::Resident] {
            if !h5_create(frame, LIMIT - used) {
                return false;
            }
            let started = match pass {
                Pass::Scan => h5_scan(),
                Pass::Resident => h5_pin(),
            };
            if !started {
                return false;
            }
            let mut generation = h5_generation();
            let ready = h5_scene(frame, standalone);
            match pass {
                Pass::Scan => {
                    let stable = generation == h5_generation();
                    match h5_load(frame, PIXELS_KERNING, ready && stable) {
                        RESIDENT => {}
                        RELOADED => {
                            h5_discard(frame);
                            continue;
                        }
                        bound @ (BOUND | DEGRADED) => {
                            let degraded = bound == DEGRADED;
                            if degraded {
                                h5_invalidate_rows(frame);
                                h5_clear_title(frame);
                            }
                            h5_chapter(frame, if degraded { 0 } else { h5_generation() });
                            generation = h5_generation();
                        }
                        _ => return false,
                    }
                }
                Pass::Resident => {
                    if !h5_end() {
                        return false;
                    }
                }
            }
            return ready
                && h5_ready(frame)
                && generation == h5_generation()
                && h5_first(frame, generation);
        }
        false
    }
}

enum Pass {
    Scan,
    Resident,
}
struct Metrics(bool);
impl Drop for Metrics {
    fn drop(&mut self) {
        if self.0 {
            unsafe { h5_cancel() }
        }
    }
}

type Frame = *mut c_void;
extern "C" {
    fn h5_scratch(f: Frame) -> bool;
    fn h5_resource(f: Frame, command: *const Command);
    fn h5_begin() -> bool;
    fn h5_cancel();
    fn h5_create(f: Frame, bytes: usize) -> bool;
    fn h5_scan() -> bool;
    fn h5_pin() -> bool;
    fn h5_generation() -> u32;
    fn h5_scene(f: Frame, standalone: bool) -> bool;
    fn h5_load(f: Frame, mode: u8, lend: bool) -> u8;
    fn h5_discard(f: Frame);
    fn h5_invalidate_rows(f: Frame);
    fn h5_clear_title(f: Frame);
    fn h5_chapter(f: Frame, generation: u32);
    fn h5_end() -> bool;
    fn h5_ready(f: Frame) -> bool;
    fn h5_first(f: Frame, generation: u32) -> bool;
    fn h5_clip(f: Frame, clip: Rect) -> Rect;
    fn h5_paint(f: Frame, command: *const Command, clip: Rect);
    fn h5_release(f: Frame);
}

// The recorder supplies a live leaf with a release hook and an active plan.
#[no_mangle]
unsafe extern "C" fn h5_stamp(frame: Frame, command: *const Command, clip: Rect) -> bool {
    let previous = h5_clip(frame, clip);
    h5_paint(frame, command, clip);
    h5_clip(frame, previous);
    h5_release(frame);
    h5_ready(frame)
}

// The host lends a contiguous command array, target, panel dimensions and an
// exclusive detached handle. The native owner outlives recording and first paint.
#[no_mangle]
unsafe extern "C" fn h5_prepare(
    frame: Frame,
    target: &Target,
    panel: &[i32; 3],
    commands: *const Command,
    count: u16,
    rows: *mut Detached,
    plan_bytes: usize,
    capacity: u8,
    id: u32,
) -> bool {
    let parent = Loan::take(rows);
    if commands.is_null() {
        return false;
    }
    let commands = core::slice::from_raw_parts(commands, count.into());
    let Some(list) = List::collect(commands, target, *panel) else {
        return false;
    };
    if !h5_scratch(frame) {
        return false;
    }
    h5_resource(
        frame,
        list.resource(id)
            .map_or(core::ptr::null(), core::ptr::from_ref),
    );
    let existing = plan_bytes.saturating_add(slot_bytes(capacity));
    list.record(frame, parent.as_ref(), existing)
}
