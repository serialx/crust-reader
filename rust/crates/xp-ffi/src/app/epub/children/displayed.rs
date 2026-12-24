//! The displayed list of a reader child, the end page, Files or Library. The record
//! overlays storage of its owner until that owner forgets the source. Native code
//! reads only the receipt and the kind.
use super::list::BandResources;
#[cfg(not(feature = "simple-band-compare"))]
use super::{
    menu_underlay::{reader_label, replay_percent, RowLabels},
    owned::Percent,
};
#[cfg(not(feature = "simple-band-compare"))]
use crate::app::epub::EpubSession;
use crate::app::{
    files::device as files,
    library_list::session as library,
    scene::{
        self,
        list::{Replay, Use},
    },
    startup::replay::Receipt,
};
use core::{
    ffi::c_void,
    mem::{offset_of, size_of},
    ptr,
};
use xp_ui::{
    ffi::SceneView,
    scene::{Command, Refresh},
};

type Raw = *mut c_void;

/// Kinds outside the reader `Screen` range (ReaderListPresentation.cpp).
pub(in crate::app) const LIBRARY: u8 = 0xfe;
pub(in crate::app) const FILES: u8 = 0xff;

/// Every pointer outlives the source. Each owner forgets it before a repaint or drop.
#[derive(Clone, Copy)]
pub(in crate::app) enum Rows {
    #[cfg(not(feature = "simple-band-compare"))]
    List(*const Command, RowLabels),
    /// The combined commands expire with each update. Rebuild both layers.
    #[cfg(not(feature = "simple-band-compare"))]
    Percent(*const Percent, *const EpubSession),
    Files(*const Command, *const files::Display),
    /// The header painter needs mutable scratch for exactly one row loan.
    Library(
        *const Command,
        *const library::Window,
        *mut library::HeaderHits,
    ),
}

#[repr(C)]
struct Record {
    receipt: Receipt,
    kind: u8,
    /// No bookmarks, or for Files a folder header that is too long to record.
    flag: bool,
    /// Every list command, or only the overlay's for percent.
    count: u16,
    rows: Rows,
}

/// One synchronous visit or copy. Matches XpReaderListDelivery. Navigation and
/// percent lend their labels from the rebuilt screen instead.
#[repr(C)]
pub(super) struct Delivery {
    record: Raw,
    visit: Use,
    context: Raw,
    out: Raw,
    text: Option<unsafe extern "C" fn(Raw, u32) -> *const u8>,
    owner: Raw,
    header: *mut library::HeaderHits,
    kind: u8,
    flag: bool,
    overlay: bool,
    repeat: bool,
}

const _: () = {
    assert!(offset_of!(Record, kind) == 52 && size_of::<Record>() <= size_of::<[u32; 18]>());
    assert!(size_of::<Record>() <= size_of::<xp_ui::reader_chrome::list::Theme>());
    assert!(size_of::<Record>() <= size_of::<xp_ui::utility::Layout>());
    assert!(size_of::<Delivery>() == 32 && offset_of!(Delivery, kind) == 28);
    // The native entry tells a direct loan from a preparation by its length.
    assert!(size_of::<BandResources>() != size_of::<Delivery>());
};

impl Delivery {
    /// Rebuild a list that outlived its activity and give its native frame to `frame`.
    /// The list lends its labels itself.
    pub(super) fn kept(receipt: *const c_void, kind: u8, frame: &mut Raw) -> Self {
        Self {
            record: receipt.cast_mut(),
            visit: None,
            context: ptr::from_mut(frame).cast(),
            out: ptr::null_mut(),
            text: None,
            owner: ptr::null_mut(),
            header: ptr::null_mut(),
            kind,
            flag: false,
            overlay: false,
            repeat: false,
        }
    }
}

pub(in crate::app) const REPLAY: Option<Replay> = Some(xp_reader_list_replay);

// Preparation has filled the receipt. The renderer publishes it only when the
// caller releases the painted frame, so no visitor can see these words early.
pub(in crate::app) unsafe fn retain(slot: Raw, kind: u8, flag: bool, count: u16, rows: Rows) {
    let record = slot.cast::<Record>();
    ptr::addr_of_mut!((*record).kind).write(kind);
    ptr::addr_of_mut!((*record).flag).write(flag);
    ptr::addr_of_mut!((*record).count).write(count);
    ptr::addr_of_mut!((*record).rows).write(rows);
}

unsafe extern "C" fn label(record: Raw, handle: u32) -> *const u8 {
    match (*record.cast::<Record>()).rows {
        Rows::Files(_, display) => files::replay_label(&*display, handle),
        Rows::Library(_, window, _) => library::replay_label(&*window, handle),
        #[cfg(not(feature = "simple-band-compare"))]
        Rows::List(_, labels) => reader_label(labels, handle),
        #[cfg(not(feature = "simple-band-compare"))]
        Rows::Percent(..) => ptr::null(),
    }
}

// The render lock pins the owner, its commands and labels through the visit.
#[no_mangle]
unsafe extern "C" fn xp_reader_list_replay(
    slot: Raw,
    visit: Use,
    context: Raw,
    out: Raw,
    repeat: bool,
) -> bool {
    if slot.is_null() || visit.is_some() != out.is_null() {
        return false;
    }
    let repeat = repeat && !out.is_null();
    #[cfg(not(feature = "simple-band-compare"))]
    if matches!((*slot.cast::<Record>()).rows, Rows::Percent(..)) {
        return percent_rows(slot, visit, context, out, repeat);
    }
    list_rows(slot, visit, context, out, repeat)
}

// Separate frames keep the menu rebuild off the plain list visit. In both, a
// refused repeatable copy falls back to one frozen plan.
#[inline(never)]
unsafe fn list_rows(slot: Raw, visit: Use, context: Raw, out: Raw, repeat: bool) -> bool {
    let record = slot.cast::<Record>();
    let commands = match (*record).rows {
        Rows::Files(commands, _) | Rows::Library(commands, ..) => commands,
        #[cfg(not(feature = "simple-band-compare"))]
        Rows::List(commands, _) => commands,
        #[cfg(not(feature = "simple-band-compare"))]
        Rows::Percent(..) => return false,
    };
    let view = SceneView {
        commands,
        text: ptr::null(),
        interactions: ptr::null(),
        generation: 1,
        command_count: (*record).count,
        text_len: 0,
        interaction_count: 0,
        refresh: Refresh::None as u8,
        reserved: 0,
    };
    let mut request = delivery(slot, visit, context, out, repeat);
    loop {
        let done = !scene::xp_native_simple_band_prepare(
            scene::SimpleScreen::ReaderList,
            ptr::null(),
            size_of::<Delivery>(),
            &view,
            ptr::null(),
            ptr::from_mut(&mut request).cast(),
        )
        .is_null();
        if done || !core::mem::take(&mut request.repeat) {
            return done;
        }
    }
}

#[inline]
unsafe fn delivery(slot: Raw, visit: Use, context: Raw, out: Raw, repeat: bool) -> Delivery {
    let record = slot.cast::<Record>();
    Delivery {
        record: slot,
        visit,
        context,
        out,
        text: Some(label),
        owner: slot,
        header: match (*record).rows {
            Rows::Library(.., header) => header,
            _ => ptr::null_mut(),
        },
        kind: (*record).kind,
        flag: (*record).flag,
        overlay: false,
        repeat,
    }
}

#[cfg(not(feature = "simple-band-compare"))]
#[inline(never)]
unsafe fn percent_rows(slot: Raw, visit: Use, context: Raw, out: Raw, repeat: bool) -> bool {
    let record = slot.cast::<Record>();
    let Rows::Percent(owner, parent) = (*record).rows else {
        return false;
    };
    let mut request = delivery(slot, visit, context, out, repeat);
    loop {
        let done = replay_percent(&*owner, &*parent, (*record).count, &mut request);
        if done || !core::mem::take(&mut request.repeat) {
            return done;
        }
    }
}
