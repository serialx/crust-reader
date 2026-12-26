//! One join budget shared by sleep event delivery and subsequent book sync.
use super::{copy, with_rows, xp_wifi_store_count, xp_wifi_store_load, Credential, Vec};
use core::ffi::{c_char, CStr};

#[repr(C)]
pub struct Radio {
    connected: extern "C" fn() -> bool,
    battery: extern "C" fn(&mut u16) -> bool,
    station: extern "C" fn(),
    scan: extern "C" fn() -> i16,
    ssid: extern "C" fn(i16, &mut [c_char; 33]),
    rssi: extern "C" fn(i16) -> i32,
    scan_delete: extern "C" fn(),
    configure: extern "C" fn(),
    disconnect: extern "C" fn(),
    begin: extern "C" fn(*const c_char, *const c_char),
    millis: extern "C" fn() -> u32,
    delay: extern "C" fn(u32),
    disable_sleep: extern "C" fn(),
    start_sync: extern "C" fn(),
    unreadable: extern "C" fn(),
    low: extern "C" fn(u16),
    no_network: extern "C" fn(),
    timeout: extern "C" fn(),
}

// Copy both C strings under the row lock. No store borrow crosses a radio call.
struct Network {
    data: Vec<u8>,
    name_len: usize,
}
impl Network {
    fn snapshot(row: &Credential) -> Option<Self> {
        let name_len = row.ssid.len();
        let mut data = Vec::new();
        data.try_reserve_exact(name_len + row.password.len() + 2)
            .ok()?;
        data.extend_from_slice(&row.ssid);
        data.push(0);
        data.extend_from_slice(&row.password);
        data.push(0);
        Some(Self { data, name_len })
    }

    fn name(&self) -> &[u8] {
        &self.data[..self.name_len]
    }
}

fn pick(radio: &Radio) -> [Option<Network>; 2] {
    if xp_wifi_store_count() <= 1 {
        return [
            with_rows(|s| s.rows.first().and_then(Network::snapshot)),
            None,
        ];
    }
    let last = with_rows(|s| copy(&s.last).ok());
    let mut first: Option<Network> = None;
    let mut second = None;
    let (mut best, mut next) = (i32::MIN, i32::MIN);
    for i in 0..(radio.scan)() {
        let mut name = [0; 33];
        (radio.ssid)(i, &mut name);
        // The native leaf writes a terminated SSID, at most 32 octets.
        let key = unsafe { CStr::from_ptr(name.as_ptr()) }.to_bytes();
        let Some(row) = with_rows(|s| Network::snapshot(&s.rows[s.find(key)?])) else {
            continue;
        };
        let rank = if last.as_deref() == Some(key) {
            i32::MAX
        } else {
            (radio.rssi)(i)
        };
        // Several access points may advertise the same saved network.
        if first.as_ref().is_some_and(|n| n.name() == key) {
            best = best.max(rank);
        } else if rank > best {
            second = first.replace(row);
            next = best;
            best = rank;
        } else if rank > next {
            second = Some(row);
            next = rank;
        }
    }
    (radio.scan_delete)();
    [first, second]
}

#[no_mangle]
pub extern "C" fn xp_sleep_network_join(
    radio: &Radio,
    allowed: bool,
    attempted: &mut bool,
    show_popup: bool,
) -> bool {
    if !allowed {
        return false;
    }
    if (radio.connected)() {
        return true;
    }
    if *attempted {
        return false;
    }
    *attempted = true;
    let mut level = 0;
    if !(radio.battery)(&mut level) {
        (radio.unreadable)();
    } else if level < 20 {
        (radio.low)(level);
        return false;
    }
    xp_wifi_store_load();
    if show_popup {
        crate::app::abi::Resources::sleep_loading();
    }
    (radio.station)();
    let choices = pick(radio);
    if choices[0].is_none() {
        (radio.no_network)();
        return false;
    }
    (radio.configure)();
    for choice in choices.iter().flatten() {
        (radio.disconnect)();
        (radio.delay)(100);
        (radio.begin)(
            choice.data.as_ptr().cast(),
            choice.data[choice.name_len + 1..].as_ptr().cast(),
        );
        let started = (radio.millis)();
        while !(radio.connected)() && (radio.millis)().wrapping_sub(started) < 10_000 {
            (radio.delay)(100);
        }
        if (radio.connected)() {
            break;
        }
        (radio.timeout)();
    }
    if !(radio.connected)() {
        return false;
    }
    (radio.disable_sleep)();
    (radio.start_sync)();
    true
}
