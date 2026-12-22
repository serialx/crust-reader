//! A painted list lends the unused end of its command arena until the
//! activity forgets the source. The first 52 bytes belong to the native recorder.
use super::{scene, PaintedList, SceneView};
use crate::app::{
    scene::list::{Replay, Use},
    startup::replay::{Binding, Delivery},
};
use core::{ffi::c_void, mem::MaybeUninit, ptr};
use xp_ui::scene::Command;

type Raw = *mut c_void;

#[repr(C)]
struct Source {
    owner: Raw,
    replay: Option<Replay>,
}

#[repr(C)]
struct Recorded {
    receipt: [MaybeUninit<u32>; 13],
    commands: *const Command,
    count: u16,
}

const SLOTS: usize = 2;
const _: () = {
    assert!(size_of::<Source>() == 8);
    assert!(size_of::<Recorded>() <= SLOTS * size_of::<Command>());
    assert!(align_of::<Recorded>() <= align_of::<Command>());
};

extern "C" {
    fn xp_native_recorded_source() -> *const Source;
}

fn slot(commands: *mut Command, capacity: u16) -> Option<*mut Recorded> {
    if commands.is_null() || capacity as usize <= SLOTS {
        return None;
    }
    Some(commands.wrapping_add(capacity as usize - SLOTS).cast())
}

#[inline(always)]
unsafe fn bands(list: Raw, view: &SceneView, delivery: *mut Delivery) -> Raw {
    let mut binding = Binding {
        slot: list,
        replay: xp_recorded_list_replay,
        delivery,
    };
    scene::xp_native_simple_band_prepare(
        scene::SimpleScreen::PaintedList,
        ptr::null(),
        0,
        view,
        &core::mem::zeroed(),
        ptr::from_mut(&mut binding).cast(),
    )
}

#[inline(always)]
pub(super) unsafe fn prepare(list: &mut PaintedList, view: &SceneView) -> Raw {
    if let Some(record) = slot(list.commands, list.capacity)
        .filter(|_| view.command_count as usize + SLOTS <= list.capacity as usize)
    {
        ptr::addr_of_mut!((*record).commands).write(view.commands);
        ptr::addr_of_mut!((*record).count).write(view.command_count);
    }
    // A full arena still paints, without publishing a receipt.
    bands(ptr::from_mut(list).cast(), view, ptr::null_mut())
}

// Check the common source pair before reading either the owner or the tail.
// A suspended dialog parent need not be the renderer's current source.
unsafe fn loan(source: *const Source, owner: Raw) -> Option<(*const Command, u16)> {
    if owner.is_null()
        || source.is_null()
        || (*source).owner != owner
        || !ptr::fn_addr_eq((*source).replay?, xp_recorded_list_replay as Replay)
    {
        return None;
    }
    let list = owner.cast::<PaintedList>();
    let record = slot((*list).commands, (*list).capacity)?;
    if record.cast_const().cast::<Source>() != source {
        return None;
    }
    let commands = (*record).commands;
    let count = (*record).count;
    if commands != (*list).commands
        || count == 0
        || count as usize + SLOTS > (*list).capacity as usize
    {
        return None;
    }
    Some((commands, count))
}

pub(in crate::app) unsafe fn parent(raw: *const c_void) -> *const c_void {
    let source = raw.cast::<Source>();
    if !source.is_null() && loan(source, (*source).owner).is_some() {
        raw
    } else {
        ptr::null()
    }
}

#[no_mangle]
unsafe extern "C" fn xp_recorded_list_replay(
    owner: Raw,
    visit: Use,
    context: Raw,
    out: Raw,
    repeat: bool,
) -> bool {
    if visit.is_some() != out.is_null() {
        return false;
    }
    let Some((commands, command_count)) = loan(xp_native_recorded_source(), owner) else {
        return false;
    };
    let view = SceneView {
        commands,
        generation: 1,
        command_count,
        ..core::mem::zeroed()
    };
    let mut rows = Delivery {
        visit,
        context,
        out,
        repeat: repeat && !out.is_null(),
        delivered: false,
    };
    // The repeat copy can fail before adoption. Fall back to a verified
    // single-use frame, with no refresh and no change of published source.
    if rows.repeat {
        bands(owner, &view, &mut rows);
        if rows.delivered {
            return true;
        }
        rows.repeat = false;
    }
    bands(owner, &view, &mut rows);
    rows.delivered
}
