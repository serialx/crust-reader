//! Synchronous section actions. The caller keeps the render lock for the
//! blocking library rebuild, and waits for the syncing frame before NTP.
use super::super::{library_list, wifi};
use crate::settings::{cbytes, copy_field, save::save};
use xp_core::i18n::ids::{STR_LIBRARY_REBUILD_DONE, STR_LIBRARY_REBUILD_FAILED};
use xp_ui::{
    model::Effect,
    settings::{actions, protocol::*},
};

#[repr(C)]
pub struct Write {
    field: *mut u8,
    capacity: usize,
    label: *const u8,
}

// A manual sync still runs when the automatic Wi-Fi hook set the flag.
pub(super) fn sync_clock(connected: bool) -> Effect {
    let clock = unsafe { &wifi::XP_WIFI_PHYSICAL };
    actions::sync(
        connected,
        || unsafe { (clock.clock_sync)() != 0 },
        || {
            crate::settings::table::live().set(
                crust_app::settings::store::values::at::clockHasBeenSynced,
                1,
            );
            save();
        },
    )
}

/// # Safety
/// A non-null write lends an exclusive settings field of the stated size.
/// Its optional dictionary label is disjoint and NUL-terminated. The field
/// loan ends before a synchronous save reads the settings singleton.
#[no_mangle]
#[inline(never)]
pub unsafe extern "C" fn xp_ui_settings_menu_edit(
    event: u8,
    index: i32,
    value: u8,
    write: *const Write,
) -> Effect {
    match event {
        SYNC => sync_clock(value != 0),
        actions::REBUILD_LIBRARY => {
            let ok = library_list::xp_library_rebuild(&mut Default::default(), value != 0);
            Effect {
                kind: if ok { COMMIT } else { RESET },
                value: i32::from(if ok {
                    STR_LIBRARY_REBUILD_DONE
                } else {
                    STR_LIBRARY_REBUILD_FAILED
                }),
                ..Effect::default()
            }
        }
        _ => {
            let effect = actions::edit(event, index, value);
            match (effect.kind, unsafe { write.as_ref() }) {
                (COMMIT, _) => {
                    save();
                }
                (SAVE_VALUE, Some(out)) if out.capacity != 0 && !out.field.is_null() => {
                    if event == actions::PICK_DICTIONARY {
                        // The section still synchronizes Quick Resume before saving.
                        if effect.value == 0 {
                            unsafe { *out.field = 0 };
                        } else if !out.label.is_null() {
                            unsafe { copy_field(out.field, out.capacity, cbytes(out.label)) };
                        }
                    } else {
                        unsafe { *out.field = effect.value as u8 };
                        save();
                    }
                }
                _ => {}
            }
            effect
        }
    }
}
