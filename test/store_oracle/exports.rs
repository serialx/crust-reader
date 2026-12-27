// SAFETY(unsafe_code): Only the temporary host oracle links these C exports. The visitor copies each borrowed field during the call.
#[no_mangle]
pub extern "C" fn oracle_state_save() {
    settings::save::save_sleep_state();
}

#[repr(u8)]
pub enum StoreProbe {
    SaveIdentity,
    LoadIdentity,
    EnsureIdentity,
    VisitServers,
}

#[no_mangle]
pub extern "C" fn oracle_probe(op: StoreProbe) -> u8 {
    oracle_driver::probe(op)
}

#[no_mangle]
pub extern "C" fn oracle_identity_fields(visit: extern "C" fn(*const u8, usize)) {
    settings::opds::browser::device(|d| {
        visit(d.id.as_ptr(), d.id.len());
        visit(d.private.as_ptr(), d.private.len());
    })
}
