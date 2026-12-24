//! What a screen remembers of the list that it shows, and a list that stays on the panel
//! while the next screen opens. The caller holds the render lock.
use super::{
    layered::{Installed, Published},
    layers::Receipt,
    target, xp_native_source_publish, Use,
};
use crate::app::{
    epub::{book_owner::log, children::list::HeaderSample},
    scene::{
        kept::{self, Head},
        kept_list,
    },
};
use core::{
    ffi::c_void,
    mem::{size_of, MaybeUninit},
};

type Raw = *mut c_void;

/// Everything that a replay needs to recognize the shown picture.
#[derive(Clone, Copy, Default)]
pub(in crate::app) struct Memo {
    pub(in crate::app) receipt: Receipt,
    pub(in crate::app) signature: u32,
    /// The battery and the clock of the header.
    pub(in crate::app) sample: Option<HeaderSample>,
}
#[cfg(target_pointer_width = "32")]
const _: () = assert!(size_of::<Memo>() == 48);

impl Memo {
    /// The picture that a replay lends, with the popups that lie above it. `source` is
    /// the PresentationSource of the screen.
    pub(in crate::app) fn published(&mut self, source: Raw) -> Published<'_> {
        Published {
            receipt: &mut self.receipt,
            source,
            signature: self.signature,
            popups: true,
        }
    }

    /// End an update after its refresh. A completed list makes `source` the source of
    /// the screen, if there is one. The panel is free before that.
    #[inline(never)]
    pub(in crate::app) unsafe fn finish(
        memo: *mut Self,
        installed: Installed,
        source: *const c_void,
        name: &str,
    ) {
        let shown = installed.finish();
        (*memo).receipt = shown.receipt;
        (*memo).signature = shown.signature;
        if shown.complete && !source.is_null() {
            xp_native_source_publish(source);
        }
        if let Some(app) = crate::app::app() {
            let text = format_args!("{name} bands={}", shown.bands);
            log::with_tail(app.epub, 2, b"FBF", text, &[]);
        }
    }
}

/// A list that Rust keeps for the next screen, with the operands that rebuild it.
#[repr(C)]
pub(in crate::app) struct Kept<T> {
    pub(in crate::app) memo: Memo,
    pub(in crate::app) operands: T,
    orientation: u8,
    // Keeps the size of the heap block of the former native receipt, so fixed heap marks do not move.
    _reserved: [MaybeUninit<u32>; 4],
}

/// Keep the shown list of `memo` while the next screen opens. After a refused allocation no
/// screen is kept, and `operands` did not run.
///
/// # Safety
/// The caller checked that the list is on the panel. `operations` uses the same `T`.
#[inline(never)]
pub(in crate::app) unsafe fn keep<T>(
    memo: &Memo,
    operations: &'static kept::Operations,
    operands: impl FnOnce() -> T,
) {
    if memo.receipt.has_options() {
        return kept::keep::<Kept<T>>(None);
    }
    let orientation = target().glyphs.orientation;
    kept::keep(kept::Kept::allocate(operations, || Kept {
        memo: *memo,
        operands: operands(),
        orientation,
        _reserved: [MaybeUninit::uninit(); 4],
    }));
}

/// The body of the `rows` function. `rebuild` records the picture into the detached rows that
/// it gets, in the orientation of the picture. It fails if the picture has changed.
pub(in crate::app) unsafe fn lend<T>(
    head: *mut Head,
    visit: Use,
    context: Raw,
    out: Raw,
    rebuild: unsafe fn(&Kept<T>, Raw) -> bool,
) -> bool {
    let kept = kept::value::<Kept<T>>(head);
    kept_list::lend_recorded(kept.orientation, visit, context, out, &mut |rows| {
        rebuild(kept, rows)
    })
}
