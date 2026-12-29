//! The XTC caller owns the same logical status target and frozen operands as an EPUB turn.
use super::{Allocation, Status};
use crate::{
    app::{
        abi,
        epub::{abi::XpEpubStatus, status_paint::prepared::Prepared},
        stable_owner,
    },
    font_runtime::{screen::PixelCheck, FontReadLease, PresentationFonts},
};
use alloc::boxed::Box;
use core::{ptr, slice};
use xp_core::glyph::{GlyphTarget, Surface};
use xp_ui::{boot::XtcOverlay, reader::status::Facts};

extern crate alloc;

pub struct XtcStatus {
    status: Status,
    paint: Prepared,
    facts: Facts,
    clear: xp_ui::scene::Rect,
    _fonts: PresentationFonts,
}

#[no_mangle]
pub unsafe extern "C" fn xp_xtc_status_prepare(
    facts: &mut Facts,
    value: &XpEpubStatus,
    overlay: &XtcOverlay,
) -> *mut XtcStatus {
    let Some(app) = crate::app::app() else {
        return ptr::null_mut();
    };
    app.epub
        .sample_status_facts(facts, crate::app::epub::abi::StatusPhase::Prepare);
    let Some(target) = crate::page_render::gray::snapshot() else {
        return ptr::null_mut();
    };
    prepare(app.resources, facts, value, overlay, target).map_or(ptr::null_mut(), Box::into_raw)
}

fn prepare(
    resources: &'static abi::Resources,
    f: &Facts,
    value: &XpEpubStatus,
    overlay: &XtcOverlay,
    target: crate::page_render::direct::Target,
) -> Option<Box<XtcStatus>> {
    let mut facts = *f;
    // Status drawing uses paddingBottom as a translation of the logical screen's bottom.
    facts.screen_height = facts.screen_height.checked_sub(overlay.padding_bottom)?;
    let top = i32::from(overlay.clear.y).saturating_sub(20).max(0) as usize;
    let bottom = (facts.screen_height + 16).min(f.screen_height).max(0) as usize;
    let mut status = Status::from_target(resources, top, bottom, target)?;
    let (_, stride, first, end) = status.region();
    status.black = Some(Allocation::allocate(
        resources,
        abi::MEMORY_DEFAULT,
        stride * (end - first),
    )?);
    let lease = unsafe { FontReadLease::acquire(status.target.fonts)? };
    let pixels = unsafe { PixelCheck::begin(status.target.fonts)? };
    let paint = unsafe { Prepared::new(&facts, value, &mut status.target)? };
    if !unsafe { value.title.bytes()? }.is_ascii() {
        unsafe { check_title_bounds(&facts, value, &status)? };
    }
    unsafe { pixels.finish()? };
    unsafe {
        stable_owner::allocate(|p: *mut XtcStatus| {
            p.write(XtcStatus {
                status,
                paint,
                facts,
                clear: overlay.clear,
                _fonts: lease.into_presentation(),
            })
        })
    }
}

pub struct FrozenStatus(Status);

/// The saved target supplies geometry and the registry. All paint goes into status-owned memory.
#[no_mangle]
pub unsafe extern "C" fn xp_xtc_status_reproduce(
    facts: &Facts,
    value: &XpEpubStatus,
    overlay: &XtcOverlay,
    target: &crate::page_render::direct::Target,
) -> *mut FrozenStatus {
    let Some(app) = crate::app::app() else {
        return ptr::null_mut();
    };
    let Some(mut status) = prepare(app.resources, facts, value, overlay, ptr::read(target)) else {
        return ptr::null_mut();
    };
    xp_xtc_status_commit(&mut status, facts);
    stable_owner::allocate(|out: *mut FrozenStatus| {
        out.write(FrozenStatus(status.status));
    })
    .map_or(ptr::null_mut(), Box::into_raw)
}

#[no_mangle]
#[inline(never)]
pub unsafe extern "C" fn xp_xtc_frozen_status_overlay(status: &FrozenStatus, t: &GlyphTarget) {
    let bytes = slice::from_raw_parts_mut(t.buffer, t.buffer_len as usize);
    status
        .0
        .overlay(bytes, t.origin_y as usize, t.rows as usize);
}

#[cfg(not(crust_shipping))]
#[no_mangle]
pub unsafe extern "C" fn xp_xtc_frozen_status_drop(status: *mut FrozenStatus) {
    drop(Box::from_raw(status));
}

// A downloaded face or combining mark can extend beyond the normal footer metrics.
// Reuse the scratch to check every possible title layout outside the retained rows.
#[inline(never)]
unsafe fn check_title_bounds(facts: &Facts, value: &XpEpubStatus, status: &Status) -> Option<()> {
    let mut probe = ptr::read(&status.target);
    let first = probe.glyphs.origin_y;
    let capacity = probe.glyphs.rows;
    if capacity <= 0 {
        return None;
    }
    for (mut y, end) in [(0, first), (first + capacity, probe.glyphs.height)] {
        while y < end {
            let rows = capacity.min(end - y);
            probe.glyphs.origin_y = y;
            probe.glyphs.rows = rows;
            probe.glyphs.buffer_len = (rows * probe.glyphs.stride) as u32;
            if Prepared::new(facts, value, &mut probe)?.has_title_ink() {
                return None;
            }
            y += rows;
        }
    }
    Some(())
}

#[no_mangle]
pub unsafe extern "C" fn xp_xtc_status_commit(status: &mut XtcStatus, sample: &Facts) {
    status.facts.battery_percent = sample.battery_percent;
    status.facts.charging = sample.charging;
    status.facts.clock = sample.clock;
    status.facts.clock_valid = sample.clock_valid;
    let clear = status.clear;
    status.status.capture(|t| {
        let glyphs = &t.glyphs;
        let bytes = slice::from_raw_parts_mut(glyphs.buffer, glyphs.buffer_len as usize);
        Surface::new(glyphs, bytes).unwrap().fill(
            clear.x.into(),
            clear.y.into(),
            clear.w.into(),
            clear.h.into(),
            false,
        );
        status.paint.paint(&status.facts, glyphs);
    });
}

#[no_mangle]
pub unsafe extern "C" fn xp_xtc_status_overlay(status: &XtcStatus, t: &GlyphTarget) {
    let band = slice::from_raw_parts_mut(t.buffer, t.buffer_len as usize);
    status
        .status
        .overlay(band, t.origin_y as usize, t.rows as usize);
}

#[cfg(not(crust_shipping))]
#[no_mangle]
pub unsafe extern "C" fn xp_xtc_status_drop(status: *mut XtcStatus) {
    drop(Box::from_raw(status));
}
