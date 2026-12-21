//! Host-only adapters. The render lock protects each source until replay pins it.
//! Native code owns the renderer, receipt storage and move-only output.
use super::{Detached, Loan, Operations, Raw, Replay, Rows, Source, Use};
use crate::bands::{Frozen, Panel, Plan, Plans, Underlay, ROWS};
use std::ptr;

extern "C" {
    fn publish_direct(renderer: Raw, owner: Raw, replay: Replay);
    fn publish_receipt(renderer: Raw, source: *const Source);
    fn borrow_root(renderer: Raw) -> *const Source;
    fn restoreMixed(splash: Replay) -> bool;
    fn portrait(renderer: Raw) -> i32;
    fn restore_angle(renderer: Raw, angle: i32);
    fn admit(renderer: Raw) -> bool;
    fn dropped();
    fn allow_frame() -> bool;
    fn adopt(out: *mut Detached, owner: Raw, ops: *const Operations);
}

// The direct pair is copied. A receipt must stay at the supplied address
// until forgotten, even when its owner and replay match a direct pair.
#[no_mangle]
unsafe extern "C" fn start(renderer: Raw) {
    publish_direct(renderer, renderer, splash);
}

#[no_mangle]
unsafe extern "C" fn publish(renderer: Raw, source: *const Source) {
    publish_receipt(renderer, source);
}

#[no_mangle]
unsafe extern "C" fn matches(
    renderer: Raw,
    storage: *const Source,
    owner: Raw,
    replay: Replay,
) -> bool {
    let root = borrow_root(renderer);
    !root.is_null()
        && root == storage
        && (*root).owner == owner
        && std::ptr::fn_addr_eq((*root).replay, replay)
}

#[no_mangle]
unsafe extern "C" fn recover() -> bool {
    restoreMixed(splash)
}

const PANEL: Panel = Panel {
    stride: 99,
    height: 528,
    forward: false,
};

// A deterministic substitute for admitted commands. An overlay changes one
// column so dropping its predecessor cannot accidentally produce a match.
enum Layer {
    Splash,
    Overlay,
}
impl Plan for Layer {
    fn replay(&mut self, first: usize, pixels: &mut [u8]) -> bool {
        for (i, row) in pixels.chunks_exact_mut(PANEL.stride).enumerate() {
            match self {
                Self::Splash => row.fill((first + i) as u8),
                Self::Overlay => row[0] ^= 0xff,
            }
        }
        true
    }
    fn signature(&self, _: u32) -> u32 {
        unreachable!()
    }
    fn bytes(&self) -> usize {
        64
    }
}

type Frame = Frozen<Layer>;

fn frame(list: Layer, underlay: Option<Underlay>) -> Option<Box<Frame>> {
    // Script allocation denial before creating host-only H6 storage.
    if !unsafe { allow_frame() } {
        return None;
    }
    Some(Box::new(Frame {
        plans: Plans {
            list,
            underlay,
            invert: false,
            popups: Box::default(),
        },
        panel: PANEL,
        scratch: vec![0; PANEL.stride * ROWS].into_boxed_slice(),
    }))
}

// Only a live frame (visitor) or a unique adopted frame (detached) may
// enter these functions. The next read invalidates the returned pixels.
unsafe extern "C" fn band(raw: Raw, first: i32, count: i32) -> *const u8 {
    (*raw.cast::<Frame>())
        .band(first as usize, count as usize)
        .map_or(ptr::null(), |row| row.as_ptr())
}
unsafe extern "C" fn scratch(raw: Raw) -> *mut u8 {
    (*raw.cast::<Frame>()).scratch.as_mut_ptr()
}
unsafe extern "C" fn charge(raw: Raw) -> usize {
    (*raw.cast::<Frame>()).plans.charge()
}
unsafe extern "C" fn release(raw: Raw) {
    drop(Box::from_raw(raw.cast::<Frame>()));
    dropped();
}

static BASIC: Operations = Operations {
    band,
    release,
    prepare: None,
    release_pixels: None,
    scratch: Some(scratch),
    plan_bytes: Some(charge),
    all_prepared: false,
};
static PREPARED: Operations = Operations {
    all_prepared: true,
    ..BASIC
};

unsafe fn transfer(frame: Box<Frame>, out: *mut Detached) {
    let ops = if frame.prepared() { &PREPARED } else { &BASIC };
    adopt(out, Box::into_raw(frame).cast(), ops);
}

// In-place transformation of a fresh native output. A failed take or
// prepare leaves no owner behind. Only the new frozen frame can release it.
#[no_mangle]
unsafe extern "C" fn overlay(source: *const Source, out: *mut Detached, repeat: bool) -> bool {
    let captured = Source::capture(source, out, repeat);
    let mut parent = Loan::take(out);
    assert!(Loan::take(out).is_none());
    if !captured || !Loan::prepare(&mut parent) {
        return false;
    }
    let underlay = Underlay::new(parent.unwrap(), PANEL);
    let Some(frame) = frame(Layer::Overlay, Some(underlay)) else {
        return false;
    };
    transfer(frame, out);
    true
}

// The caller supplies count full rows or the frame's very own strip.
unsafe extern "C" fn paint(raw: Raw, dst: *mut u8, first: i32, count: i32) -> bool {
    let src = band(raw, first, count);
    if src.is_null() || dst.is_null() {
        return false;
    }
    if dst.cast_const() != src {
        ptr::copy_nonoverlapping(src, dst, count as usize * PANEL.stride);
    }
    true
}

unsafe extern "C" fn splash(
    renderer: Raw,
    visitor: Option<Use>,
    context: Raw,
    out: *mut Detached,
    _: bool,
) -> bool {
    if renderer.is_null() || visitor.is_some() != out.is_null() {
        return false;
    }
    let saved = portrait(renderer);
    let prepared = if admit(renderer) {
        frame(Layer::Splash, None)
    } else {
        None
    };
    restore_angle(renderer, saved);
    let Some(frame) = prepared else { return false };
    if let Some(visit) = visitor {
        // The visitor may replace the renderer's source before painting.
        let owner = Box::into_raw(frame).cast();
        let mut rows = Rows {
            owner,
            paint,
            popup: None,
            scratch: scratch(owner),
        };
        visit(context, &mut rows);
        release(owner);
    } else {
        transfer(frame, out);
    }
    true
}
