//! The documented sidecar template inserts a catalog ID as an unquoted number.
use crate::json::Value;
use xp_core::json::reader::MAX_DEPTH;

fn delimiter(byte: u8) -> bool {
    matches!(
        byte,
        b'{' | b'}' | b'[' | b']' | b',' | b':' | b' ' | b'\t' | b'\r' | b'\n' | b'"'
    )
}

// Keep the buffer length and every later offset. Blanks replace redundant digits
// before the sign so both positive and negative integers remain valid tokens.
fn normalize(raw: &mut [u8]) {
    let mut at = 0;
    while at < raw.len() {
        if raw[at] == b'"' {
            at += 1;
            while at < raw.len() {
                let byte = raw[at];
                at += 1;
                if byte == b'"' {
                    break;
                }
                if byte == b'\\' && at < raw.len() {
                    at += 1;
                }
            }
        } else if delimiter(raw[at]) {
            at += 1;
        } else {
            let start = at;
            while at < raw.len() && !delimiter(raw[at]) {
                at += 1;
            }
            let digits = start + usize::from(raw[start] == b'-');
            if raw.get(digits) != Some(&b'0') || !raw[digits..at].iter().all(u8::is_ascii_digit) {
                continue;
            }
            let mut keep = digits;
            while keep + 1 < at && raw[keep] == b'0' {
                keep += 1;
            }
            if keep > digits {
                raw[start..keep].fill(b' ');
                if digits > start {
                    raw[keep - 1] = b'-';
                }
            }
        }
    }
}

pub(crate) fn parse(bytes: &mut [u8]) -> Result<Value<'_>, xp_core::json::reader::Error> {
    normalize(bytes);
    Value::parse(bytes, MAX_DEPTH)
}

/// # Safety
/// The buffer is exclusively owned and writable until the call returns.
#[cfg(not(crust_shipping))]
#[no_mangle]
pub unsafe extern "C" fn xp_plugin_sidecar_document(data: *mut u8, len: usize) -> bool {
    if data.is_null() {
        return false;
    }
    let bytes = core::slice::from_raw_parts_mut(data, len);
    parse(bytes).is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    extern crate alloc;
    #[test]
    fn documented_template_keeps_the_old_numeric_value() {
        let mut bytes = *br#"{"book_id":00123,"text":"00123","neg":-0007,"zero":000}"#;
        assert!(Value::parse(&bytes, MAX_DEPTH).is_err());
        normalize(&mut bytes);
        let doc = Value::parse(&bytes, MAX_DEPTH).unwrap();
        assert_eq!(doc.member(b"book_id").integer(), Some(123));
        assert_eq!(doc.member(b"neg").integer(), Some(-7));
        assert_eq!(doc.member(b"zero").integer(), Some(0));
        assert_eq!(doc.member(b"text").bytes, br#""00123""#);
    }

    #[test]
    fn other_non_json_metadata_is_skipped() {
        for input in [
            b"{id:00123}" as &[u8],
            b"[001.2]",
            b"[002e3]",
            b"[+003]",
            b"['04']",
            b"[01]tail",
            b"[01,]",
        ] {
            let mut bytes = alloc::vec::Vec::from(input);
            normalize(&mut bytes);
            assert!(Value::parse(&bytes, MAX_DEPTH).is_err());
        }
    }
}
