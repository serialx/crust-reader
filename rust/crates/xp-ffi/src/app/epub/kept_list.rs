//! A list that stays on the panel while the next screen opens.
//!
//! The activity is gone when a popup or a restore asks for the rows. The screen keeps the receipt
//! of the shown picture, the texts of its option popups and what it needs to build the list again.
//! The painter compares the new list with the receipt, so a changed source lends no rows.
//! Every function here needs the render lock.
use super::{
    option_popup::layer::Copy as SavedOptions, render::actions::DetachedRows, toolbar_bands,
};
use crate::app::{
    epub::children::list::HeaderSample,
    scene::{
        kept::{self, Head, Kept, Operations},
        list::{layers::Saved, Use},
    },
};
use core::{
    cell::UnsafeCell,
    ffi::c_void,
    mem::{offset_of, size_of, MaybeUninit},
    ptr,
};

type Raw = *mut c_void;

/// ListBandPresentation::Popup and its kinds.
#[repr(C)]
#[derive(Clone, Copy)]
struct Popup {
    operand: *const c_void,
    value: i16,
    kind: u8,
}
const EMPTY: u8 = 0;
const MESSAGE: u8 = 1;
const OPTIONS: u8 = 3;
const SAVED_OPTIONS: u8 = 5;

/// ListBandPresentation::Receipt. NavigationList.cpp checks the offsets.
#[repr(C)]
#[derive(Clone, Copy)]
pub(in crate::app) struct Receipt {
    source: [*const c_void; 2],
    status: HeaderSample,
    digest: u32,
    pub(in crate::app) commands: u16,
    flags: u8,
    popups: [Popup; 2],
    popup_digest: u32,
}
#[cfg(target_pointer_width = "32")]
const _: () = {
    assert!(size_of::<Receipt>() == 52 && offset_of!(Receipt, commands) == 28);
    assert!(offset_of!(Receipt, popups) == 32 && size_of::<Popup>() == 8);
    assert!(offset_of!(Popup, value) == 4 && offset_of!(Popup, kind) == 6);
};

/// The kept screen with the operands `T` of its list.
pub(in crate::app) struct Screen<T> {
    receipt: Receipt,
    orientation: u8,
    _options: [Option<SavedOptions>; 2],
    operands: UnsafeCell<T>,
}

extern "C" {
    /// Set the renderer orientation without a translation.
    fn xp_native_sleep_orientation(value: u8);
}

#[inline(never)]
unsafe fn orientation() -> u8 {
    let mut target = MaybeUninit::uninit();
    crate::page_render::direct::xp_native_render_target(target.as_mut_ptr());
    target.assume_init_ref().glyphs.orientation
}

/// The renderer cannot take the live popup widgets of the receipt, so copy their texts.
unsafe fn own_options(receipt: &mut Receipt) -> Option<[Option<SavedOptions>; 2]> {
    let mut saved = [None, None];
    for (popup, copy) in receipt.popups.iter_mut().zip(&mut saved) {
        match popup.kind {
            EMPTY | MESSAGE => {}
            OPTIONS => {
                let options = copy.insert(SavedOptions::of(popup.operand)?);
                popup.operand = options.raw();
                popup.kind = SAVED_OPTIONS;
            }
            _ => return None,
        }
    }
    Some(saved)
}

/// The block that was refused. Both keep no screen.
pub(in crate::app) enum Refused {
    Options,
    Screen,
}

/// Copy the picture at `shown`, a completed native receipt. After a refusal `operands` has not run.
pub(in crate::app) unsafe fn copy<T>(
    operations: &'static Operations,
    shown: *const c_void,
    operands: impl FnOnce() -> T,
) -> Result<Kept<Screen<T>>, Refused> {
    let mut receipt = shown.cast::<Receipt>().read();
    receipt.source = [ptr::null(); 2];
    let options = own_options(&mut receipt).ok_or(Refused::Options)?;
    let orientation = orientation();
    Kept::allocate(operations, || Screen {
        receipt,
        orientation,
        _options: options,
        operands: UnsafeCell::new(operands()),
    })
    .ok_or(Refused::Screen)
}

/// The operands of a screen. They stay at this address until its destruction.
pub(in crate::app) unsafe fn operands<T>(head: *const Head) -> *mut T {
    kept::value::<Screen<T>>(head.cast_mut()).operands.get()
}

/// The body of the `rows` function of an owner. `rebuild` gives the list to native `DetachedRows`.
#[inline(always)]
pub(in crate::app) unsafe fn rows<T>(
    head: *mut Head,
    visit: Use,
    context: Raw,
    out: Raw,
    rebuild: impl FnOnce(&mut T, &Receipt, Raw) -> bool,
) -> bool {
    let screen = kept::value::<Screen<T>>(head);
    let mut frozen = DetachedRows::EMPTY;
    let current = orientation();
    xp_native_sleep_orientation(screen.orientation);
    let ready = rebuild(
        &mut *screen.operands.get(),
        &screen.receipt,
        ptr::from_mut(&mut frozen).cast(),
    );
    xp_native_sleep_orientation(current);
    ready && toolbar_bands::deliver(frozen, visit, context, out)
}
