//! Synchronous clock service. The loop waits for the syncing frame before NTP.
use super::super::wifi;
use crate::settings::save::save;
use crust_app::settings::clock::{self, SyncResult};

// A manual sync still runs when the automatic Wi-Fi hook set the flag.
pub(super) fn sync_clock(connected: bool) -> SyncResult {
    let clock = unsafe { &wifi::XP_WIFI_PHYSICAL };
    clock::sync(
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
