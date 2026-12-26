//! Card and wire codecs. All spans are borrowed for one synchronous call.
use super::abi::Text;
use crate::json::Value;
use core::fmt::{self, Write};
use xp_core::json::{reader::Kind, write_display};

pub(super) struct Output<'a> {
    pub bytes: &'a mut [u8],
    pub used: usize,
}
impl Write for Output<'_> {
    fn write_str(&mut self, s: &str) -> fmt::Result {
        self.put(s.as_bytes())
    }
}
impl Output<'_> {
    pub fn put(&mut self, bytes: &[u8]) -> fmt::Result {
        let end = self.used.checked_add(bytes.len()).ok_or(fmt::Error)?;
        self.bytes
            .get_mut(self.used..end)
            .ok_or(fmt::Error)?
            .copy_from_slice(bytes);
        self.used = end;
        Ok(())
    }
    pub fn string(&mut self, bytes: &[u8]) -> fmt::Result {
        write_display(bytes, |part| self.put(part))
    }
}

#[no_mangle]
pub unsafe extern "C" fn xp_sync_offered(response: Text) -> bool {
    Value::parse(response.bytes().unwrap_or_default(), 4)
        .is_ok_and(|v| v.member(b"sync_version").uint() == Some(2))
}

#[no_mangle]
pub unsafe extern "C" fn xp_session_ack(response: Text, id: Text) -> bool {
    let Ok(root) = Value::parse(response.bytes().unwrap_or_default(), 4) else {
        return false;
    };
    root.member(b"accepted_session_ids")
        .elements()
        .any(|v| v.decoded().ok().as_deref() == id.bytes())
}

#[repr(C)]
pub struct Line {
    pub(super) start: i64,
    pub(super) seconds: u32,
    pub(super) zone: i32,
    pub(super) document: [u8; 33],
    pub(super) chip: bool,
}

#[no_mangle]
pub unsafe extern "C" fn xp_session_read(bytes: Text, out: &mut Line) -> bool {
    let Ok(root) = Value::parse(bytes.bytes().unwrap_or_default(), 4) else {
        return false;
    };
    let Ok(doc) = root.member(b"doc").decoded() else {
        return false;
    };
    if doc.len() != 32 || !doc.iter().all(u8::is_ascii_hexdigit) {
        return false;
    }
    out.document[..32].copy_from_slice(&doc);
    out.document[32] = 0;
    out.start = root
        .member(b"start")
        .uint()
        .and_then(|n| i64::try_from(n).ok())
        .unwrap_or(0);
    out.seconds = root
        .member(b"secs")
        .uint()
        .and_then(|n| u32::try_from(n).ok())
        .unwrap_or(0);
    out.zone = core::str::from_utf8(root.member(b"tz").bytes)
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(0);
    out.chip = root.member(b"clk").uint() == Some(1);
    out.start.checked_add(i64::from(out.seconds)).is_some()
}

#[cfg(feature = "app-test")]
#[no_mangle]
pub unsafe extern "C" fn xp_session_encode(
    out: *mut u8,
    size: usize,
    line: &Line,
    path: Text,
    title: Text,
    from: u16,
    to: u16,
) -> usize {
    // SAFETY: the frozen native writer lends disjoint initialized inputs and writable output.
    unsafe {
        encode_line(
            core::slice::from_raw_parts_mut(out, size),
            line,
            path.bytes().unwrap_or_default(),
            title.bytes().unwrap_or_default(),
            from,
            to,
        )
    }
}

pub(super) fn encode_line(
    out: &mut [u8],
    line: &Line,
    path: &[u8],
    title: &[u8],
    from: u16,
    to: u16,
) -> usize {
    let mut w = Output {
        bytes: out,
        used: 0,
    };
    let mut encode = || -> fmt::Result {
        w.put(br#"{"doc":"#)?;
        w.string(&line.document[..32])?;
        write!(
            w,
            ",\"start\":{},\"secs\":{},\"tz\":{},\"from\":{},\"to\":{},\"title\":",
            line.start, line.seconds, line.zone, from, to
        )?;
        w.string(title)?;
        if !path.is_empty() {
            w.put(br#","path":"#)?;
            w.string(path)?;
        }
        if line.chip {
            w.put(br#","clk":1"#)?;
        }
        w.put(b"}")
    };
    if encode().is_ok() {
        w.used
    } else {
        0
    }
}

// Unversioned cursor. Never replace a future format with an older one.
#[no_mangle]
pub unsafe extern "C" fn xp_session_offset(bytes: Text, account: Text, offset: &mut usize) -> bool {
    let Ok(root) = Value::parse(bytes.bytes().unwrap_or_default(), 4) else {
        return false;
    };
    if root.kind != Kind::Object
        || root
            .members()
            .any(|(k, _)| !matches!(k.bytes, br#""account""# | br#""offset""#))
    {
        return false;
    }
    let Ok(previous) = root.member(b"account").decoded() else {
        return false;
    };
    let Some(n) = root
        .member(b"offset")
        .uint()
        .and_then(|n| usize::try_from(n).ok())
    else {
        return false;
    };
    *offset = if Some(previous.as_ref()) == account.bytes() {
        n
    } else {
        0
    };
    true
}

#[no_mangle]
pub unsafe extern "C" fn xp_session_cursor(
    out: *mut u8,
    size: usize,
    account: Text,
    offset: usize,
) -> usize {
    let mut w = Output {
        bytes: core::slice::from_raw_parts_mut(out, size),
        used: 0,
    };
    if w.put(br#"{"account":"#).is_err()
        || w.string(account.bytes().unwrap_or_default()).is_err()
        || write!(w, ",\"offset\":{offset}}}").is_err()
    {
        return 0;
    }
    w.used
}
