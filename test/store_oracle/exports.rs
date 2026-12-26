// SAFETY(unsafe_code): Only the temporary host oracle links these C exports. The visitor copies each borrowed field during the call.
#[no_mangle]
pub extern "C" fn oracle_state_save() {
    settings::save::save_sleep_state()
}

#[no_mangle]
pub extern "C" fn oracle_identity(load: bool) -> bool {
    settings::opds::browser::device(|d| if load { d.load() } else { d.save() })
}

#[no_mangle]
pub extern "C" fn oracle_identity_fields(visit: extern "C" fn(*const u8, usize)) {
    settings::opds::browser::device(|d| {
        visit(d.id.as_ptr(), d.id.len());
        visit(d.private.as_ptr(), d.private.len());
    })
}
