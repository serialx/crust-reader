//! The owner lends the rendered frame and preview storage until forget.
//! Only the list service reads or changes the native receipt prefix.
use super::*;
use scene::list::{Replay, Use};
use text_settings::preview;

type Raw = *mut c_void;

#[repr(C)]
struct Saved {
    receipt: [MaybeUninit<u32>; 13],
    owner: *const Owner,
    font: i32,
    count: u16,
}

#[repr(C)]
pub(super) struct Delivery {
    visit: Use,
    context: Raw,
    rows: Raw,
}

#[repr(C)]
struct Bands {
    ops: preview::Ops,
    storage: Raw,
    slot: Raw,
    replay: Replay,
    delivery: *const Delivery,
    caption: *const u8,
    label: unsafe extern "C" fn(Raw, u32) -> *const u8,
    publish: unsafe extern "C" fn(Raw, i32, u16),
    font: i32,
    padding: i16,
    gap: i16,
}

const _: () = {
    assert!(size_of::<Saved>() == 64 && core::mem::offset_of!(Saved, owner) == 52);
    assert!(size_of::<Saved>() <= size_of::<Hits>() && align_of::<Saved>() <= align_of::<Hits>());
    assert!(size_of::<Bands>() == 44 && size_of::<Delivery>() == 12);
};

extern "C" {
    fn xp_native_simple_current(slot: Raw) -> bool;
}

// The hit map must be consumed before writing any part of the slot.
pub(super) unsafe fn remember(owner: &Owner, font: i32, count: u16) {
    let saved = owner.scratch.get().cast::<Saved>();
    ptr::addr_of_mut!((*saved).owner).write(owner);
    ptr::addr_of_mut!((*saved).font).write(font);
    ptr::addr_of_mut!((*saved).count).write(count);
}

#[inline(always)]
pub(super) unsafe fn prepare(
    owner: &Owner,
    font: i32,
    view: &SceneView,
    paint: &Paint,
    delivery: *const Delivery,
) -> bool {
    let f = &*owner.frame.get();
    let args = Bands {
        ops: preview::Ops {
            layout: preview::layout,
            record: preview::record,
        },
        storage: owner.native.get().cast(),
        slot: owner.scratch.get().cast(),
        replay: xp_text_settings_replay,
        delivery,
        caption: f.caption.as_ptr(),
        label: band_label,
        publish,
        font,
        padding: f.layout.preview_padding,
        gap: f.layout.theme.spacing,
    };
    !scene::xp_native_simple_band_prepare(
        scene::SimpleScreen::TextSettings,
        ptr::from_ref(&args).cast(),
        size_of::<Bands>(),
        view,
        paint,
        args.storage,
    )
    .is_null()
}

// The render lock pins this owner. A popup can change the receipt during
// the visit. Detached rows own their pixels even for a repeat request.
#[no_mangle]
unsafe extern "C" fn xp_text_settings_replay(
    slot: Raw,
    visit: Use,
    context: Raw,
    rows: Raw,
    _repeat: bool,
) -> bool {
    if slot.is_null() || visit.is_some() != rows.is_null() || !xp_native_simple_current(slot) {
        return false;
    }
    let saved = slot.cast::<Saved>();
    let owner = &*(*saved).owner;
    let count = (*saved).count;
    let commands = (*owner.frame.get()).commands.as_slice();
    if count == 0 || usize::from(count) > commands.len() {
        return false;
    }
    let view = SceneView {
        commands: commands.as_ptr(),
        text: ptr::null(),
        interactions: ptr::null(),
        generation: 1,
        command_count: count,
        text_len: 0,
        interaction_count: 0,
        refresh: xp_ui::scene::Refresh::None as u8,
        reserved: 0,
    };
    prepare(
        owner,
        (*saved).font,
        &view,
        &owner.paint(),
        &Delivery {
            visit,
            context,
            rows,
        },
    )
}
