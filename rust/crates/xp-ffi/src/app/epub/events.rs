//! Reader payload formatting; borrow the subscriber table for one synchronous write.
use super::{abi::XpEpubSessionEvent, app_abi::Text as XpAppText};
#[cfg(target_os = "none")]
use crate::plugin;
use crate::plugin::{Event, Var};
use core::ffi::c_char;
#[cfg(not(target_os = "none"))]
#[path = "../../../../../../test/plugin_policy/edges/ports.rs"]
mod host;
#[cfg(not(target_os = "none"))]
pub(crate) use host::{emit, Ports};
#[cfg(all(not(target_os = "none"), not(feature = "app-test")))]
pub(crate) use host::{Append, Codec};

#[cfg(target_os = "none")]
pub(in crate::app) type Ports = *const [plugin::Subscriber; 8];

#[cfg(target_os = "none")]
#[inline(never)]
pub(in crate::app) unsafe fn emit(table: &Ports, event: Event, vars: &[Var]) {
    let event = event as u32;
    // SAFETY: the loop task owns the table for this synchronous emission.
    let table = &**table;
    if plugin::xp_plugin_any(table, event) {
        plugin::outbox::with_line(|line| plugin::emit(table, None, event, vars, line));
    }
}

unsafe fn terminated(text: XpAppText) -> *const c_char {
    if text.len == 0 {
        c"".as_ptr()
    } else {
        text.data.cast()
    }
}
// Decimal strings include their terminator; sizes match the native payload buffers.
fn decimal<const N: usize>(value: i64) -> [u8; N] {
    let mut out = [0; N];
    let mut n = value.unsigned_abs();
    let mut used = 0;
    loop {
        out[used] = b'0' + (n % 10) as u8;
        used += 1;
        n /= 10;
        if n == 0 {
            break;
        }
    }
    if value < 0 {
        out[used] = b'-';
        used += 1;
    }
    out[..used].reverse();
    out
}
fn var(key: &core::ffi::CStr, value: *const c_char) -> Var {
    Var {
        key: key.as_ptr(),
        value,
    }
}
#[inline(never)]
pub(super) unsafe fn open(ports: &Ports, path: XpAppText) {
    emit(ports, Event::ReaderOpen, &[var(c"book", terminated(path))]);
}
// percent comes from export_percent and is in 0–100.
pub(super) unsafe fn exit(ports: &Ports, path: XpAppText, percent: i32, end_percent: i32) {
    progress(ports, Event::ReaderExit, path, percent, end_percent);
}

// reader.exit fires after the sleep drain. Include the current progress now.
pub(super) unsafe fn sleep(ports: &Ports, book: Option<(XpAppText, i32, i32)>) {
    if let Some((path, percent, end_percent)) = book.filter(|(path, _, _)| path.len != 0) {
        progress(ports, Event::SleepEnter, path, percent, end_percent);
    } else {
        emit(ports, Event::SleepEnter, &[]);
    }
}

#[inline(never)]
unsafe fn progress(ports: &Ports, event: Event, path: XpAppText, percent: i32, end_percent: i32) {
    let percent = decimal::<8>(percent.into());
    let end_percent = decimal::<8>(end_percent.into());
    emit(
        ports,
        event,
        &[
            var(c"book", terminated(path)),
            var(c"percent", percent.as_ptr().cast()),
            var(c"end_percent", end_percent.as_ptr().cast()),
        ],
    );
}
#[inline(never)]
pub(super) unsafe fn session(
    ports: &Ports,
    path: XpAppText,
    document: XpAppText,
    event: &XpEpubSessionEvent,
) {
    let start = decimal::<24>(event.start_time);
    let end = decimal::<24>(event.end_time);
    let duration = decimal::<16>(event.duration_seconds.into());
    let from = decimal::<8>(event.start_progress.into());
    let to = decimal::<8>(event.end_progress.into());
    emit(
        ports,
        Event::ReaderSession,
        &[
            var(c"book", terminated(path)),
            var(c"document", terminated(document)),
            var(c"start_time", start.as_ptr().cast()),
            var(c"end_time", end.as_ptr().cast()),
            var(c"duration_seconds", duration.as_ptr().cast()),
            var(c"start_progress_bp", from.as_ptr().cast()),
            var(c"end_progress_bp", to.as_ptr().cast()),
            var(c"progress_scale", c"10000".as_ptr()),
        ],
    );
}

#[cfg(not(feature = "app-test"))]
impl super::abi::XpEpubLeaves {
    pub(in crate::app) unsafe fn emit_sleep(&self, info: Option<(i32, i32)>) {
        // state_open_path lends the terminated app path through the synchronous append.
        let book = info.map(|(start, end)| ((self.state_open_path)(), start, end));
        sleep(&self.event_ports(), book);
    }
}

#[cfg(all(feature = "chapter-test", not(feature = "app-test")))]
#[no_mangle]
unsafe extern "C" fn xp_test_emit_sleep(
    leaves: &super::abi::XpEpubLeaves,
    info: &super::app_abi::Screenshot,
) {
    leaves.emit_sleep(
        (info.reader_type != 0).then_some((info.progress_percent, info.end_progress_percent)),
    );
}
