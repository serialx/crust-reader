//! What every kept list shares: the receipt of its picture and its orientation, and the loan of the
//! rebuilt rows. The screen adds the operands that rebuild its commands. The native painter records
//! the picture again and compares it with the receipt. Every function here needs the render lock.
use super::{
    kept::{self, Head, Kept},
    list::{self, xp_native_splash_adopt, Operations, Replay, Rows, Use},
};
use crate::app::{app, epub::band_geometry::BandGeometry};
use core::{
    cell::Cell,
    ffi::c_void,
    mem::{offset_of, size_of, MaybeUninit},
    ptr,
};

type Raw = *mut c_void;

#[derive(Clone, Copy)]
#[repr(C)]
struct Popup {
    message: Raw,
    value: i16,
    kind: u8,
}
const MESSAGE: u8 = 1;

/// ListBandPresentation::Receipt.
#[repr(C)]
struct Receipt {
    owner: Cell<Raw>,
    replay: Option<Replay>,
    status: [u16; 7],
    pixels: u32,
    commands: u16,
    flags: u16,
    popups: [Popup; 2],
    outside: u32,
}
#[cfg(target_pointer_width = "32")]
const _: () = {
    assert!(size_of::<Receipt>() == 52 && offset_of!(Receipt, status) == 8);
    assert!(offset_of!(Receipt, pixels) == 24 && offset_of!(Receipt, commands) == 28);
    assert!(offset_of!(Receipt, popups) == 32 && offset_of!(Receipt, outside) == 48);
    assert!(offset_of!(Popup, kind) == 6 && size_of::<Popup>() == 8);
};

/// The native painter reads `operands` behind the receipt, so their order is fixed.
#[repr(C)]
pub(in crate::app) struct Picture<T> {
    receipt: Receipt,
    pub(in crate::app) operands: T,
    orientation: u8,
    // Keeps the heap block of the former native owner, so fixed heap marks do not move.
    _reserved: [MaybeUninit<u32>; 3],
}

impl<T> Picture<T> {
    /// The commands of the displayed frame.
    pub(in crate::app) fn commands(&self) -> u16 {
        self.receipt.commands
    }
    /// The receipt, for the native painter.
    pub(in crate::app) fn slot(&self) -> Raw {
        ptr::from_ref(self).cast_mut().cast()
    }
    /// Lend `owner` to the native painter as the source of the labels during `paint`.
    pub(in crate::app) fn with_owner(&self, owner: Raw, paint: impl FnOnce() -> bool) -> bool {
        self.receipt.owner.set(owner);
        let painted = paint();
        self.receipt.owner.set(ptr::null_mut());
        painted
    }
}

/// Copy the picture that `slot` records and keep it while the next screen opens. After a refused
/// allocation no screen is kept, and `operands` did not run.
///
/// # Safety
/// `slot` holds the receipt of the displayed list. `operations` uses the same `T`.
#[inline(never)]
pub(in crate::app) unsafe fn keep<T>(
    slot: Raw,
    operations: &'static kept::Operations,
    operands: impl FnOnce() -> T,
) {
    let shown = slot.cast::<Receipt>();
    // A message is a string in flash. No option dialog opens over these screens, and its texts
    // would end with the activity.
    if (*shown).popups.iter().any(|p| p.kind > MESSAGE) {
        return kept::keep::<Picture<T>>(None);
    }
    let orientation = list::target().glyphs.orientation;
    kept::keep(Kept::allocate(operations, || Picture {
        receipt: Receipt {
            owner: Cell::new(ptr::null_mut()),
            replay: None,
            ..shown.read()
        },
        operands: operands(),
        orientation,
        _reserved: [MaybeUninit::uninit(); 3],
    }));
}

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

/// The body of the `rows` function of a kept list. `rebuild` paints the picture into the detached
/// rows that it gets, in the orientation of the picture. It fails if the picture has changed.
pub(in crate::app) unsafe fn lend<T>(
    head: *mut Head,
    visit: Use,
    context: Raw,
    out: Raw,
    rebuild: unsafe fn(&Picture<T>, Raw) -> bool,
) -> bool {
    let Some(app) = app() else { return false };
    let picture = kept::value::<Picture<T>>(head);
    let mut rows = Detached::EMPTY;
    let current = list::target().glyphs.orientation;
    (app.epub.render_orientation)(picture.orientation);
    let ready = rebuild(picture, ptr::from_mut(&mut rows).cast());
    (app.epub.render_orientation)(current);
    ready && deliver(rows, visit, context, out)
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

/// `lend` for a picture that Rust recorded. `rebuild` fills the detached rows that it gets.
#[allow(dead_code)]
#[inline(never)]
pub(in crate::app) unsafe fn lend_recorded(
    orientation: u8,
    visit: Use,
    context: Raw,
    out: Raw,
    rebuild: &mut dyn FnMut(Raw) -> bool,
) -> bool {
    let Some(app) = app() else { return false };
    let mut rows = Detached {
        flags: [false; 2],
        owner: ptr::null_mut(),
        operations: ptr::null(),
    };
    let current = list::target().glyphs.orientation;
    (app.epub.render_orientation)(orientation);
    let ready = rebuild(ptr::from_mut(&mut rows).cast());
    (app.epub.render_orientation)(current);
    ready && deliver(rows, visit, context, out)
}
