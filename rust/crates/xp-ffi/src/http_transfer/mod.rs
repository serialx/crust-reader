pub(crate) mod abi;
// The OPDS browser borrows one native HTTP client for its visit. The host
// parity oracle includes this file and compiles the same module.
#[cfg(not(any(test, feature = "app-test")))]
#[path = "opds.rs"]
pub(crate) mod opds;
pub(crate) mod text;
mod transfer;
pub(crate) use transfer::xp_http_transfer_retire_n5_n6_c2_c4_b2;
pub(crate) mod url;
pub(crate) use abi::Leaves;
use abi::*;

#[no_mangle]
#[inline(never)]
pub unsafe extern "C" fn xp_wifi_guard_enter_retire_n7_s1_s2_w3b(
    radio: *const RadioLeaves,
    log: *const Diagnostics,
) -> GuardToken {
    let mut previous_mode = 1;
    if ((*radio).get_ps)(&mut previous_mode) != 0 {
        previous_mode = 1;
    }
    let error = ((*radio).set_ps)(0);
    if error != 0 {
        ((*log).emit)(
            Diagnostic::GuardEnterFailed,
            Bytes::EMPTY,
            Bytes::EMPTY,
            error as usize,
            0,
        );
    }
    GuardToken { previous_mode }
}

#[no_mangle]
#[inline(never)]
pub unsafe extern "C" fn xp_wifi_guard_exit_retire_n7_s1_s2_w3b(
    token: GuardToken,
    radio: *const RadioLeaves,
    log: *const Diagnostics,
) {
    if token.previous_mode == 0 {
        return;
    }
    let error = ((*radio).set_ps)(token.previous_mode);
    if error != 0 {
        ((*log).emit)(
            Diagnostic::GuardRestoreFailed,
            Bytes::EMPTY,
            Bytes::EMPTY,
            error as usize,
            0,
        );
    }
}

#[cfg(any(all(test, feature = "app-test"), not(feature = "app-test")))]
pub(crate) use abi::RadioLeaves;
