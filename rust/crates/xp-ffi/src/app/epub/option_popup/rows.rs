//! The published rows under an option popup, borrowed under the render lock.
//! A live popup asks their owner to draw it. The white fallback lends its own.
use super::*;
use crate::app::scene::list;
use core::mem::{offset_of, size_of};
use xp_ui::scene::Refresh;

type Raw = *mut c_void;

// PresentationSource.h. Both layouts are checked again by RustEpubResources.cpp.
#[repr(C)]
struct Published {
    owner: Raw,
    replay: list::Replay,
}
#[repr(C)]
struct Request {
    message: *const u8,
    bounds: &'static [i32; 4],
    selection: i32,
    refresh: unsafe extern "C" fn(*const c_void),
    options: Raw,
}
#[repr(C)]
struct Update {
    request: Request,
    drawn: bool,
}
const _: () = {
    let w = size_of::<usize>();
    assert!(size_of::<Published>() == 2 * w && offset_of!(Published, replay) == w);
    assert!(size_of::<Request>() == 5 * w && offset_of!(Request, bounds) == w);
    assert!(offset_of!(Request, selection) == 2 * w && offset_of!(Request, refresh) == 3 * w);
    assert!(offset_of!(Request, options) == 4 * w);
};

// The row owner calls this after it installs the composed frame.
unsafe extern "C" fn refresh(_: *const c_void) {
    (crate::app::app().unwrap().resources.refresh)(Refresh::Fast as u8);
}

/// False leaves the previous picture: no rows, no popup support or a refusal.
#[inline(never)]
pub(super) unsafe fn submit(source: *const c_void, options: Raw) -> bool {
    static BOUNDS: [i32; 4] = [0; 4];
    let source = &*source.cast::<Published>();
    let mut update = Update {
        request: Request {
            message: core::ptr::null(),
            bounds: &BOUNDS,
            selection: (XP_EPUB_OPTIONS.rows.selection)(options),
            refresh,
            options,
        },
        drawn: false,
    };
    let context = core::ptr::from_mut(&mut update).cast();
    (source.replay)(
        source.owner,
        Some(xp_option_visit),
        context,
        core::ptr::null_mut(),
        false,
    );
    update.drawn
}

#[no_mangle]
unsafe extern "C" fn xp_option_visit(context: Raw, rows: *mut list::Rows) {
    let update = &mut *context.cast::<Update>();
    if let Some(popup) = (*rows).popup {
        update.drawn = popup((*rows).owner, core::ptr::from_ref(&update.request).cast());
    }
}

/// One owned frame and its operations for the length of a visit.
struct Loan {
    owner: Raw,
    operations: &'static list::Operations,
}

#[no_mangle]
unsafe extern "C" fn xp_option_paint(raw: Raw, out: *mut u8, first: i32, count: i32) -> bool {
    let loan = &*raw.cast::<Loan>();
    let pixels = (loan.operations.band)(loan.owner, first, count);
    if pixels.is_null() {
        return false;
    }
    if out.cast_const() != pixels {
        let stride = crate::app::epub::band_geometry::BandGeometry::current().stride;
        core::ptr::copy_nonoverlapping(pixels, out, count as usize * stride);
    }
    true
}

/// Consumes the frame. A detached handle releases it later, a visitor's loan
/// ends here. Option frames never lend their strip as redraw scratch.
#[cfg(feature = "band-only")]
#[inline(never)]
pub(super) unsafe fn deliver(
    owner: Raw,
    operations: &'static list::Operations,
    visit: list::Use,
    context: Raw,
    out: Raw,
) {
    if !out.is_null() {
        list::xp_native_splash_adopt(out, owner, operations);
        return;
    }
    let mut loan = Loan { owner, operations };
    if let Some(visit) = visit {
        let mut rows = list::Rows {
            owner: core::ptr::from_mut(&mut loan).cast(),
            paint: xp_option_paint,
            popup: None,
            scratch: core::ptr::null_mut(),
        };
        visit(context, &mut rows);
    }
    (operations.release)(owner);
}
