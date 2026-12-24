//! The command arena holds the receipt immediately after the painted commands.
//! Only the list service reads the prefix. MenuRows is the native row adapter's view.
use super::*;
use core::ffi::c_char;

#[repr(C)]
struct MenuRows {
    network: Raw,
    labels: [*const c_char; 6],
    cut: *mut Command,
}

#[repr(C)]
struct Menu {
    receipt: Receipt,
    rows: MenuRows,
    commands: *const Command,
    used: usize,
}

#[cfg(target_pointer_width = "32")]
const _: () = {
    assert!(size_of::<Menu>() == 92 && align_of::<Menu>() <= align_of::<Command>());
    assert!(core::mem::offset_of!(Menu, rows) == 52 && size_of::<MenuRows>() == 32);
    assert!(core::mem::offset_of!(MenuRows, cut) == 28);
};

const SLOTS: usize = size_of::<Menu>().div_ceil(size_of::<Command>());

// The render lock keeps the commands, labels and optional selector alive until
// forget_command_source before rebuild or exit. The spare region is exclusive.
pub(in crate::app) unsafe fn record(
    commands: *const Command,
    used: usize,
    spare: *mut Command,
    count: usize,
    network: Raw,
    labels: [*const c_char; 6],
) -> Option<Binding> {
    if count < SLOTS
        || used == 0
        || commands.is_null()
        || spare.is_null()
        || commands.wrapping_add(used) != spare
    {
        return None;
    }
    let cut = if network.is_null() && count > SLOTS {
        spare.add(count - 1)
    } else {
        ptr::null_mut()
    };
    let menu = spare.cast::<Menu>();
    ptr::addr_of_mut!((*menu).rows).write(MenuRows {
        network,
        labels,
        cut,
    });
    ptr::addr_of_mut!((*menu).commands).write(commands);
    ptr::addr_of_mut!((*menu).used).write(used);
    Some(binding(menu.cast()))
}

fn binding(slot: Raw) -> Binding {
    Binding {
        slot,
        replay: xp_menu_replay,
        delivery: ptr::null_mut(),
    }
}

/// Freeze a rebuilt network menu into `out` if it still has the picture of the receipt in `slot`.
pub(in crate::app) unsafe fn freeze_network(
    slot: Raw,
    network: Raw,
    commands: &[Command],
    out: Raw,
) -> bool {
    let mut rows = MenuRows {
        network,
        labels: [ptr::null(); 6],
        cut: ptr::null_mut(),
    };
    binding(slot).deliver(
        SimpleScreen::NetworkModes,
        &Scene {
            commands,
            text: &[],
            interactions: &[],
            generation: 1,
            refresh: Refresh::None,
        },
        &Paint {
            context: ptr::from_mut(&mut rows).cast(),
            clear: None,
            text: None,
            resource_valid: None,
            resource: None,
        },
        Delivery {
            visit: None,
            context: ptr::null_mut(),
            out,
            repeat: false,
            delivered: false,
        },
    )
}

// Overlays can visit a menu that is no longer the top source. Only the repeat
// copier requires current identity. A denied copy falls back to one frozen plan.
#[no_mangle]
unsafe extern "C" fn xp_menu_replay(
    slot: Raw,
    visit: Use,
    context: Raw,
    out: Raw,
    repeat: bool,
) -> bool {
    if slot.is_null() || visit.is_some() != out.is_null() {
        return false;
    }
    let menu = slot.cast::<Menu>();
    let commands = (*menu).commands;
    let used = (*menu).used;
    if commands.is_null()
        || !(1..=128).contains(&used)
        || commands.wrapping_add(used) != slot.cast()
    {
        return false;
    }
    let screen = if (*menu).rows.network.is_null() {
        SimpleScreen::SettingsRoot
    } else {
        SimpleScreen::NetworkModes
    };
    let scene = Scene {
        commands: core::slice::from_raw_parts(commands, used),
        text: &[],
        interactions: &[],
        generation: 1,
        refresh: Refresh::None,
    };
    let paint = Paint {
        context: ptr::addr_of_mut!((*menu).rows).cast(),
        clear: None,
        text: None,
        resource_valid: None,
        resource: None,
    };
    let deliver = |repeat| {
        binding(slot).deliver(
            screen,
            &scene,
            &paint,
            Delivery {
                visit,
                context,
                out,
                repeat,
                delivered: false,
            },
        )
    };
    (repeat && !out.is_null() && deliver(true)) || deliver(false)
}
