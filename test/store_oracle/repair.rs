#![forbid(unsafe_code)]

use super::{settings::opds, StoreProbe};

/// The caller distinguishes a refused decode from an ordinary failed load.
pub(super) fn probe(op: StoreProbe) -> u8 {
    match op {
        StoreProbe::VisitServers => opds::device::reload().map(u8::from).unwrap_or(2),
        StoreProbe::SaveIdentity => opds::browser::device(|d| u8::from(d.save())),
        StoreProbe::LoadIdentity => opds::browser::device(|d| {
            let ok = d.load();
            if d.decode_failed {
                2
            } else {
                u8::from(ok)
            }
        }),
        StoreProbe::EnsureIdentity => {
            opds::browser::device(|d| if d.ensure_loaded() { 1 } else { 2 })
        }
    }
}
