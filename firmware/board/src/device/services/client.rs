//! Guest diagnostics do not print names or radio addresses, even on a debug build.
use super::c_char;

#[unsafe(no_mangle)]
extern "C" fn xp_net_addresses(ap: bool, _: *const c_char, _: *const c_char) {
    esp_println::println!("Web server ready ap={}", ap);
}
#[unsafe(no_mangle)]
extern "C" fn xp_net_connected(_: *const c_char) {
    esp_println::println!("WiFi connected");
}

#[unsafe(no_mangle)]
extern "C" fn xp_prepare_join_network() -> bool {
    // The board has no armed restart target. Continue through the application's
    // in-process entry into Join Network.
    false
}
