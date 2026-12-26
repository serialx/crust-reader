// SAFETY(unsafe_code): This test driver owns a single synchronous fixture for each call.
// Compiled with the live request parser, JSON writer and typed SDK bridge.
unsafe extern "C" {
    fn next_loan(slot: usize, n: usize);
    fn loaned(ok: bool);
    fn before_clear(sdk: *mut c_void);
    fn deleting();
    fn refuse(index: i32);
}

#[no_mangle]
unsafe extern "C" fn run_request(services: &Rpc) -> bool {
    crypto(core::ptr::null_mut(), services).is_ok()
}

#[no_mangle]
unsafe extern "C" fn replacements() {
    let sdk = xp_web_crypto_new();
    assert!(!sdk.is_null());
    let mut loans = Loans::default();
    for i in 0..4 {
        loans.replace(i, 11 + i);
    }
    loans.replace(2, 31);
    refuse(1);
    loans.replace(1, 19);
    assert!(loans.0[1].is_none());
    refuse(-1);
    loans.replace(1, 0);
    before_clear(sdk);
    loans.release(false);
    assert!(loans.0.iter().all(Option::is_none));
    xp_web_crypto_clear(sdk);
    drop(loans);
    xp_web_crypto_delete(sdk);
}
