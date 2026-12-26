#![forbid(unsafe_code)]
//! Session timestamps follow the status bar RTC when plausible, even if the
//! monotonic trusted clock once ran ahead of it.
use super::{
    native,
    session_log::{encode_line, Line},
    Vec,
};

pub(in crate::app) fn clock() -> (i64, bool) {
    match native::chip() {
        Some(now) => (now, true),
        None => (native::trusted(), false),
    }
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
        zone: native::zone(start),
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
    native::write_history(&mut buffer[..n + 2])
}
