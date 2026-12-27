// SAFETY(unsafe_code): The TLS and catalog host fixtures lend their SDK transport until close.
use super::*;
/// # Safety
/// The caller has checked cancellation. The SDK borrows receive only
/// while sending. Close frees the client and may read failure synchronously.
/// For minting, token is writable and the caller retains the response bytes
/// while using its view. The radio and diagnostics outlive the exchange.
#[no_mangle]
pub unsafe extern "C" fn xp_plugin_exchange(
    leaves: &crate::http_transfer::Leaves,
    ctx: *mut c_void,
    send: SendRequest,
    close: unsafe extern "C" fn(*mut c_void, *const Response),
    path: Span,
    token: *mut View,
) -> i32 {
    exchange_request(leaves, ctx, send, close, path, token)
}
