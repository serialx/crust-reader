#![forbid(unsafe_code)]

use super::{settings::opds, StoreProbe};

pub(super) fn probe(op: StoreProbe) -> u8 {
    let load = match op {
        StoreProbe::LoadIdentity => true,
        StoreProbe::SaveIdentity => false,
        StoreProbe::EnsureIdentity | StoreProbe::VisitServers => return 0,
    };
    opds::browser::device(|d| u8::from(if load { d.load() } else { d.save() }))
}
