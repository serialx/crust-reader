//! Non-shipping read-only transport check. The host supplies a local endpoint
//! over USB. Only the digest, lengths and timings of the public fixture leave
//! the device. No UI events, sleep, automatic time sync or card updates.
use super::{console, protection, radio};
use core::{ffi::c_char, fmt::Write};
use crust_board::http::Buffer;
use embassy_time::Instant;
use sha2::{Digest, Sha256};

#[repr(C)]
struct Bytes {
    data: *const u8,
    len: usize,
}
struct Fixture {
    sha: Sha256,
    total: usize,
}
unsafe extern "C" {
    safe fn board_probe_join() -> bool;
    fn board_probe_fetch(
        url: *const c_char,
        state: *mut core::ffi::c_void,
        sink: unsafe extern "C" fn(*mut core::ffi::c_void, Bytes) -> bool,
    ) -> u32;
}
unsafe extern "C" fn receive(raw: *mut core::ffi::c_void, data: Bytes) -> bool {
    // SAFETY: measure lends its exclusive context during synchronous receive.
    let s = unsafe { &mut *raw.cast::<Fixture>() };
    if data.len == 0 {
        return true;
    }
    if data.len > 2 * 1024 * 1024 - s.total {
        return false;
    }
    // SAFETY: the app lends this verified response chunk until receive returns.
    let b = unsafe { core::slice::from_raw_parts(data.data, data.len) };
    s.sha.update(b);
    s.total += b.len();
    true
}
fn endpoint(watchdog: &mut protection::Guard) -> ([u8; 4], u16) {
    if cfg!(feature = "client_loopback") {
        return ([10, 0, 2, 2], 19872);
    }
    loop {
        esp_println::println!("NETC waiting");
        let start = Instant::now();
        let mut input = [0; 10];
        let mut count = 0;
        while start.elapsed().as_millis() < 1500 {
            let byte = console::board_read();
            if byte < 0 {
                super::board_delay(10);
                watchdog.frame_completed();
                continue;
            }
            input[count] = byte as u8;
            count += 1;
            if count == input.len() {
                let [_, _, _, _, a, b, c, d, h, l] = input;
                let ip = [a, b, c, d];
                let port = u16::from_be_bytes([h, l]);
                if &input[..4] == b"NETC"
                    && core::net::Ipv4Addr::from(ip).is_private()
                    && port >= 1024
                    && port < u16::MAX
                {
                    return (ip, port);
                }
                break;
            }
        }
    }
}
fn measure(ip: [u8; 4], port: u16, tls: bool, cut: bool) -> bool {
    let mut url = Buffer::default();
    let protocol = if tls { "https" } else { "http" };
    let path = if cut { "cut" } else { "whole" };
    let host = core::net::Ipv4Addr::from(ip);
    if write!(url, "{protocol}://{host}:{port}/{path}\0").is_err() {
        return false;
    }
    let mut s = Fixture {
        sha: Sha256::new(),
        total: 0,
    };
    let start = Instant::now();
    // SAFETY: url is terminated and the callback context lives through all retries.
    let code = unsafe {
        board_probe_fetch(
            url.bytes().as_ptr().cast(),
            core::ptr::from_mut(&mut s).cast(),
            receive,
        )
    };
    let elapsed = start.elapsed().as_micros();
    let hash = s.sha.finalize();
    esp_println::println!(
        "NETC tls={} cut={} result={} bytes={} us={} free={} hash={:x}",
        tls,
        cut,
        code,
        s.total,
        elapsed,
        esp_alloc::HEAP.free(),
        hash
    );
    code == 0 && s.total > 0
}
pub(super) fn run(mounted: bool, watchdog: &mut protection::Guard) -> ! {
    let (ip, port) = endpoint(watchdog);
    esp_println::println!("NETC mounted={} before={}", mounted, esp_alloc::HEAP.free());
    let t = Instant::now();
    let mut ok = mounted && board_probe_join();
    esp_println::println!(
        "NETC joined={} us={} free={}",
        ok,
        t.elapsed().as_micros(),
        esp_alloc::HEAP.free()
    );
    for tls in [false, true] {
        for cut in [false, true] {
            watchdog.frame_completed();
            ok = ok && measure(ip, port + u16::from(tls), tls, cut);
        }
    }
    radio::board_disconnect(true);
    esp_println::println!("NETC done={} free={}", ok, esp_alloc::HEAP.free());
    loop {
        watchdog.frame_completed();
        super::board_delay(50);
    }
}
