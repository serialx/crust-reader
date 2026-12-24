//! The published rows under an option popup, borrowed under the render lock.
//! A live popup asks their owner to draw it. The white fallback lends its own.
use super::*;
use crate::app::{
    presentation_source::Source,
    scene::{
        list,
        overlay::{self, Answer, Request},
    },
};

type Raw = *mut c_void;

/// False leaves the previous picture: no rows, no popup support or a refusal.
#[inline(never)]
pub(super) unsafe fn submit(source: *const c_void, options: Raw) -> bool {
    static BOUNDS: [i32; 4] = [0; 4];
    let request = Request {
        message: core::ptr::null(),
        bounds: &BOUNDS,
        progress: (XP_EPUB_OPTIONS.rows.selection)(options),
        refresh: crate::app::popup::fast,
        options,
    };
    let answer = overlay::above(source.cast::<Source>(), &request);
    if answer == Answer::Refused {
        list::log_failure(b"Option popup refused by the screen below");
    }
    answer == Answer::Drawn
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
