//! Session timestamps follow the status bar RTC when plausible, even if the
//! monotonic trusted clock once ran ahead of it.
use super::{
    session_log::{encode_line, Line},
    sessions, Vec,
};

pub(in crate::app) fn clock() -> (i64, bool) {
    match sessions::chip() {
        Some(now) => (now, true),
        None => (sessions::trusted(), false),
    }
}

unsafe extern "C" {
    safe fn xp_history_zone(start: i64) -> i32;
    fn xp_history_write(buffer: *mut u8, length: usize) -> bool;
}

pub(in crate::app) fn append(
    document: &[u8],
    path: &[u8],
    title: &[u8],
    start: i64,
    chip: bool,
    seconds: u32,
    from: u16,
    to: u16,
) -> bool {
    let document = document.split(|&b| b == 0).next().unwrap_or_default();
    if document.len() != 32 || !document.iter().all(u8::is_ascii_hexdigit) {
        return false;
    }
    let mut line = Line {
        start,
        seconds,
        zone: xp_history_zone(start),
        document: [0; 33],
        chip,
    };
    line.document[..32].copy_from_slice(document);
    let title = &title[..title.len().min(80)];
    let title = &title[..xp_core::utf8::safe_truncate(title)];
    // Match the uploader's 512-byte window. Leave room for a leading
    // repair newline and the trailing newline in the same allocation.
    let mut buffer = Vec::new();
    if buffer.try_reserve_exact(514).is_err() {
        return false;
    }
    buffer.resize(514, 0);
    let mut n = encode_line(&mut buffer[1..512], &line, path, title, from, to);
    if n == 0 {
        n = encode_line(&mut buffer[1..512], &line, &[], title, from, to);
    }
    if n == 0 {
        return false;
    }
    buffer[n + 1] = b'\n';
    // SAFETY: n <= 511 by construction. The file leaf may also write byte zero.
    unsafe { xp_history_write(buffer.as_mut_ptr(), n + 1) }
}

#[cfg(feature = "app-test")]
mod host {
    use super::*;
    use crate::app::abi::Text;
    #[no_mangle]
    unsafe extern "C" fn xp_test_history_append(
        doc: Text,
        path: Text,
        title: Text,
        start: i64,
        chip: bool,
        seconds: u32,
        from: u16,
        to: u16,
    ) -> bool {
        // SAFETY: the fixture holds all three strings until append returns.
        unsafe {
            append(
                doc.bytes().unwrap_or_default(),
                path.bytes().unwrap_or_default(),
                title.bytes().unwrap_or_default(),
                start,
                chip,
                seconds,
                from,
                to,
            )
        }
    }
    #[no_mangle]
    unsafe extern "C" fn xp_test_history_clock(chip: *mut bool) -> i64 {
        let (now, rtc) = clock();
        // SAFETY: optional fixture output is writable for this call.
        if let Some(out) = unsafe { chip.as_mut() } {
            *out = rtc;
        }
        now
    }
}
