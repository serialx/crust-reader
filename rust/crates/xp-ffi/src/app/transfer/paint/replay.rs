//! The render lock pins the commands and frame-owned strings until forget.
//! Native list services construct and update only the receipt prefix.
use super::*;
use crate::app::{
    scene::{list::Use, SimpleScreen},
    startup::replay::{xp_native_simple_current, Binding, Delivery, Receipt},
};
use xp_ui::scene::Scene;

#[repr(C)]
struct Record {
    receipt: Receipt,
    labels: Labels,
    commands: *const Command,
    used: usize,
}

#[cfg(target_pointer_width = "32")]
const _: () = {
    assert!(size_of::<Record>() <= size_of::<[u64; 32]>());
    assert!(align_of::<Record>() <= align_of::<u64>());
    assert!(core::mem::offset_of!(Record, labels) == 52 && size_of::<Labels>() == 92);
    assert!(core::mem::offset_of!(Labels, calibre) == 88);
};

fn binding(slot: *mut c_void) -> Binding {
    Binding {
        slot,
        replay: xp_transfer_replay,
        delivery: ptr::null_mut(),
    }
}

pub(super) unsafe fn record(
    slot: *mut [u64; 32],
    labels: &Labels,
    commands: &[Command],
) -> Binding {
    let saved = slot.cast::<Record>();
    ptr::addr_of_mut!((*saved).labels).copy_from_nonoverlapping(labels, 1);
    ptr::addr_of_mut!((*saved).commands).write(commands.as_ptr());
    ptr::addr_of_mut!((*saved).used).write(commands.len());
    binding(slot.cast())
}

#[no_mangle]
unsafe extern "C" fn xp_transfer_replay(
    slot: *mut c_void,
    visit: Use,
    context: *mut c_void,
    out: *mut c_void,
    repeat: bool,
) -> bool {
    if slot.is_null() || visit.is_some() != out.is_null() || !xp_native_simple_current(slot) {
        return false;
    }
    let saved = slot.cast::<Record>();
    let commands = (*saved).commands;
    let used = (*saved).used;
    if commands.is_null() || used == 0 || used > 16 {
        return false;
    }
    deliver(
        slot,
        visit,
        context,
        out,
        repeat,
        core::slice::from_raw_parts(commands, used),
    )
}

// Keep the scene and paint bindings out of the receipt validation frame.
#[inline(never)]
unsafe fn deliver(
    slot: *mut c_void,
    visit: Use,
    context: *mut c_void,
    out: *mut c_void,
    repeat: bool,
    commands: &[Command],
) -> bool {
    let saved = slot.cast::<Record>();
    let scene = Scene {
        commands,
        text: &[],
        interactions: &[],
        generation: 1,
        refresh: Refresh::None,
    };
    let paint = Paint {
        context: ptr::addr_of_mut!((*saved).labels).cast(),
        clear: None,
        text: None,
        resource_valid: None,
        resource: None,
    };
    // A failed copy cannot fall back to pixels while the radio is still live.
    binding(slot).deliver(
        SimpleScreen::Transfer,
        &scene,
        &paint,
        Delivery {
            visit,
            context,
            out,
            repeat: repeat && !out.is_null(),
            delivered: false,
        },
    )
}
