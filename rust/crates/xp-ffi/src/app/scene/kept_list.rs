//! The loan of the rebuilt rows of a kept list. The receipt of its picture is in list/memo.rs, and
//! the screen adds the operands that rebuild its commands. Every function here needs the render lock.
use super::list::{self, xp_native_splash_adopt, Operations, Rows, Use};
use crate::app::{app, epub::band_geometry::BandGeometry};
use core::{
    ffi::c_void,
    mem::{offset_of, size_of},
    ptr,
};

type Raw = *mut c_void;

/// DetachedRows.
#[repr(C)]
pub(in crate::app) struct Detached {
    flags: [bool; 2],
    owner: Raw,
    operations: *const Operations,
}
#[cfg(target_pointer_width = "32")]
const _: () = assert!(size_of::<Detached>() == 12 && offset_of!(Detached, owner) == 4);

impl Detached {
    pub(in crate::app) const EMPTY: Self = Self {
        flags: [false; 2],
        owner: ptr::null_mut(),
        operations: ptr::null(),
    };
}
impl Drop for Detached {
    fn drop(&mut self) {
        if let Some(operations) = unsafe { self.operations.as_ref() } {
            unsafe { (operations.release)(self.owner) }
        }
    }
}

/// Lend the rows to `visit` without popups, or move them to `out`.
pub(in crate::app) unsafe fn deliver(
    mut rows: Detached,
    visit: Use,
    context: Raw,
    out: Raw,
) -> bool {
    let Some(operations) = rows.operations.as_ref() else {
        return false;
    };
    if let Some(visit) = visit {
        let mut lent = Rows {
            owner: ptr::from_mut(&mut rows).cast(),
            paint: xp_kept_list_paint,
            popup: None,
            scratch: operations
                .scratch
                .map_or(ptr::null_mut(), |scratch| scratch(rows.owner)),
        };
        visit(context, &mut lent);
    } else {
        let owner = rows.owner;
        rows.operations = ptr::null();
        xp_native_splash_adopt(out, owner, operations);
    }
    true
}

#[no_mangle]
unsafe extern "C" fn xp_kept_list_paint(raw: Raw, out: *mut u8, first: i32, count: i32) -> bool {
    let rows = &*raw.cast::<Detached>();
    let pixels = ((*rows.operations).band)(rows.owner, first, count);
    if pixels.is_null() {
        return false;
    }
    if out.cast_const() != pixels {
        ptr::copy_nonoverlapping(pixels, out, BandGeometry::current().stride * count as usize);
    }
    true
}

/// The body of the `rows` function of a kept list. `rebuild` records the picture again into the detached
/// rows that it gets, in the orientation of the picture. It fails if the picture has changed.
#[inline(never)]
pub(in crate::app) unsafe fn lend_recorded(
    orientation: u8,
    visit: Use,
    context: Raw,
    out: Raw,
    rebuild: &mut dyn FnMut(Raw) -> bool,
) -> bool {
    let Some(app) = app() else { return false };
    let mut rows = Detached::EMPTY;
    let current = list::target().glyphs.orientation;
    (app.epub.render_orientation)(orientation);
    let ready = rebuild(ptr::from_mut(&mut rows).cast());
    (app.epub.render_orientation)(current);
    ready && deliver(rows, visit, context, out)
}
