//! Transfer and Calibre callbacks. The station and AP share NETC's owner.
use super::{Action, Handle, submit};
use crate::device::radio;
use core::ffi::c_char;
use crust_board::{
    radio::Mode,
    server::{CHANNEL, CLIENTS, GATEWAY, HOTSPOT},
};
use embassy_net::{Ipv4Address, Ipv4Cidr, StaticConfigV4};
use embassy_sync::once_lock::OnceLock;
use esp_radio::wifi::ap::AccessPointConfig;

#[unsafe(no_mangle)]
extern "C" fn xp_web_sta() {
    radio::board_station();
}

#[unsafe(no_mangle)]
extern "C" fn xp_web_ap() {
    if radio::network().mode == Some(Mode::Station) {
        radio::board_disconnect(true);
    }
}

#[unsafe(no_mangle)]
extern "C" fn xp_web_ap_begin() -> bool {
    let ap = AccessPointConfig::default()
        .with_ssid(HOTSPOT.try_into().expect("fixed hotspot name"))
        .with_channel(CHANNEL)
        .with_max_connections(CLIENTS.into());
    let net = StaticConfigV4 {
        address: Ipv4Cidr::new(Ipv4Address::from(GATEWAY), 24),
        gateway: None,
        dns_servers: Default::default(),
    };
    let result = radio::access_point(ap, net);
    if result == Err(crust_board::http::Error::Memory) {
        super::super::http::memory_error();
    }
    result.is_ok()
}

#[unsafe(no_mangle)]
extern "C" fn xp_web_ap_end() {
    if radio::network().mode == Some(Mode::AccessPoint) {
        radio::board_disconnect(true);
    }
}

#[unsafe(no_mangle)]
extern "C" fn xp_web_off() {
    radio::board_disconnect(true);
}

#[unsafe(no_mangle)]
extern "C" fn xp_web_ssid(ap: bool, out: &mut [u8; 33]) {
    if ap {
        out.fill(0);
        out[..HOTSPOT.len()].copy_from_slice(HOTSPOT.as_bytes());
    } else {
        radio::station_name(out);
    }
}

#[unsafe(no_mangle)]
extern "C" fn xp_web_hostname() -> *const c_char {
    static NAME: OnceLock<[u8; 31]> = OnceLock::new();
    NAME.get_or_init(|| {
        let mut name = *b"CrossPoint-Reader-000000000000\0";
        let hex = b"0123456789ABCDEF";
        for (i, b) in esp_hal::efuse::base_mac_address()
            .as_bytes()
            .iter()
            .enumerate()
        {
            name[18 + 2 * i] = hex[(b >> 4) as usize];
            name[19 + 2 * i] = hex[(b & 15) as usize];
        }
        name
    })
    .as_ptr()
    .cast()
}

#[unsafe(no_mangle)]
extern "C" fn xp_web_radio_mode() -> u32 {
    match radio::network().mode {
        None => 0,
        Some(Mode::Station) => 1,
        Some(Mode::AccessPoint) => 2,
    }
}

#[unsafe(no_mangle)]
extern "C" fn xp_web_station_connected() -> bool {
    radio::board_connected()
}

#[unsafe(no_mangle)]
extern "C" fn xp_web_rssi() -> i32 {
    radio::rssi()
}

#[unsafe(no_mangle)]
extern "C" fn xp_web_wifi_awake() {
    radio::board_wifi_awake();
}

#[unsafe(no_mangle)]
extern "C" fn xp_web_mdns_start() {
    submit(Action::Mdns(true));
}

#[unsafe(no_mangle)]
extern "C" fn xp_web_mdns_end() {
    submit(Action::Mdns(false));
}

#[unsafe(no_mangle)]
extern "C" fn xp_web_dns_start() -> Handle {
    // The app passes this opaque token back on stop. No DNS object or
    // buffer leaves the executor, including during a radio mode switch.
    static ACTIVE: u8 = 0;
    if submit(Action::Captive(true)) == 0 {
        core::ptr::from_ref(&ACTIVE).cast_mut().cast()
    } else {
        core::ptr::null_mut()
    }
}

#[unsafe(no_mangle)]
extern "C" fn xp_web_dns_next(_: Handle) {
    // The UDP listener runs continuously on the Embassy executor.
}

#[unsafe(no_mangle)]
extern "C" fn xp_web_dns_stop(_: Handle) {
    submit(Action::Captive(false));
}
