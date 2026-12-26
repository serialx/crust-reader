#![forbid(unsafe_code)]
//! The firmware decoder's byte-consumption rules, including malformed UTF-8.

/// Returns a codepoint and advances `position`; NUL and end do not advance.
#[optimize(speed)]
pub fn next(bytes: &[u8], position: &mut usize) -> Option<u32> {
    let start = *position;
    let lead = *bytes.get(start)?;
    if lead < 0x80 {
        if lead == 0 {
            return None;
        }
        *position += 1;
        return Some(lead as u32);
    }
    let (count, minimum) = match lead {
        0xc0..=0xdf => (2, 0x80),
        0xe0..=0xef => (3, 0x800),
        0xf0..=0xf7 => (4, 0x10000),
        _ => {
            *position += 1;
            return Some(0xfffd);
        }
    };
    let mut cp = u32::from(lead & ((1 << (7 - count)) - 1));
    for i in 1..count {
        let byte = bytes.get(start + i).copied().unwrap_or(0);
        if byte & 0xc0 != 0x80 {
            *position += i;
            return Some(0xfffd);
        }
        cp = (cp << 6) | u32::from(byte & 0x3f);
    }
    if cp < minimum || (0xd800..=0xdfff).contains(&cp) || cp > 0x10ffff {
        *position += 1;
        return Some(0xfffd);
    }
    *position += count;
    Some(cp)
}

pub fn encode(cp: u32, out: &mut [u8; 4]) -> usize {
    if cp < 0x80 {
        out[0] = cp as u8;
        return 1;
    }
    let n = if cp < 0x800 {
        out[0] = (0xc0 | (cp >> 6)) as u8;
        2
    } else if cp < 0x10000 {
        out[0] = (0xe0 | (cp >> 12)) as u8;
        out[1] = (0x80 | ((cp >> 6) & 0x3f)) as u8;
        3
    } else {
        out[0] = (0xf0 | (cp >> 18)) as u8;
        out[1] = (0x80 | ((cp >> 12) & 0x3f)) as u8;
        out[2] = (0x80 | ((cp >> 6) & 0x3f)) as u8;
        4
    };
    out[n - 1] = (0x80 | (cp & 0x3f)) as u8;
    n
}
fn codepoint_len(lead: u8) -> usize {
    match lead {
        0xc0..=0xdf => 2,
        0xe0..=0xef => 3,
        0xf0..=0xf7 => 4,
        _ => 1,
    }
}
pub fn safe_truncate(bytes: &[u8]) -> usize {
    if bytes.is_empty() {
        return 0;
    }
    let mut lead = bytes.len() - 1;
    while lead > 0 && bytes[lead] & 0xc0 == 0x80 {
        lead -= 1;
    }
    if lead > 0 && bytes.len() - lead < codepoint_len(bytes[lead]) {
        lead
    } else {
        bytes.len()
    }
}
pub fn remove_last(bytes: &[u8]) -> usize {
    if bytes.is_empty() {
        return 0;
    }
    let mut pos = bytes.len() - 1;
    while pos > 0 && bytes[pos] & 0xc0 == 0x80 {
        pos -= 1;
    }
    pos
}
pub fn may_compose(bytes: &[u8]) -> bool {
    bytes.iter().any(|b| matches!(b, 0xcc | 0xcd | 0xe1))
}
/// Emits borrowed bytes only for the callback duration. A rejected absorbed offset stops emission.
pub fn compose(
    bytes: &[u8],
    emit: &mut impl FnMut(&[u8]),
    absorbed: &mut impl FnMut(u32) -> bool,
) -> bool {
    use crate::text::{combining, compose_pair};
    if !may_compose(bytes) {
        emit(bytes);
        return true;
    }
    let mut pos = 0;
    let mut base = None;
    let mut source = 0u32;
    let mut encoded = [0; 4];
    let mut emit_cp = |cp| {
        let n = encode(cp, &mut encoded);
        emit(&encoded[..n]);
    };
    while let Some(cp) = next(bytes, &mut pos) {
        let current = source;
        source = source.wrapping_add(1);
        if let Some(composed) = base.and_then(|b| compose_pair(b, cp)) {
            if !absorbed(current) {
                return false;
            }
            base = Some(composed);
            continue;
        }
        if let Some(b) = base.take() {
            emit_cp(b);
        }
        if combining(cp) {
            emit_cp(cp);
        } else {
            base = Some(cp);
        }
    }
    if let Some(b) = base {
        emit_cp(b);
    }
    true
}
/// Input excludes the terminator; output never grows and preserves uncomposed raw bytes.
#[optimize(speed)]
pub fn compose_in_place(bytes: &mut [u8]) -> usize {
    use crate::text::{combining, compose_pair};
    let mut read = 0;
    let mut write = 0;
    let mut base_start = 0;
    let mut base = 0;
    let mut encoded = [0; 4];
    loop {
        let start = read;
        let Some(cp) = next(bytes, &mut read) else {
            break;
        };
        if let Some(composed) = compose_pair(base, cp) {
            write = base_start;
            let n = encode(composed, &mut encoded);
            bytes[write..write + n].copy_from_slice(&encoded[..n]);
            write += n;
            base = composed;
        } else {
            base_start = write;
            bytes.copy_within(start..read, write);
            write += read - start;
            base = if combining(cp) { 0 } else { cp };
        }
    }
    write
}

/// An oversized word consumes at least one complete glyph, even on a narrow screen.
pub fn fitting_prefix(
    word: &[u8],
    measure_first: bool,
    mut fits: impl FnMut(&[u8]) -> bool,
) -> usize {
    let mut fit = 0;
    while fit < word.len() {
        let mut next = fit + 1;
        while next < word.len() && word[next] & 0xc0 == 0x80 {
            next += 1;
        }
        if (measure_first || fit > 0) && !fits(&word[..next]) {
            return if fit == 0 { next } else { fit };
        }
        fit = next;
    }
    fit
}

#[cfg(test)]
mod tests {
    use super::next;
    #[test]
    fn malformed_consumption() {
        for (bytes, consumed) in [
            (b"\x80".as_slice(), 1),
            (b"\xff", 1),
            (b"\xc0\xaf", 1),
            (b"\xe0\x80\xaf", 1),
            (b"\xed\xa0\x80", 1),
            (b"\xf4\x90\x80\x80", 1),
            (b"\xe2\x82x", 2),
            (b"\xf0\x90\x80", 3),
            (b"\xf8\x80", 1),
        ] {
            let mut pos = 0;
            assert_eq!(next(bytes, &mut pos), Some(0xfffd));
            assert_eq!(pos, consumed);
        }
        let mut pos = 0;
        assert_eq!(next(b"\0x", &mut pos), None);
        assert_eq!(pos, 0);
        assert_eq!(next("é".as_bytes(), &mut pos), Some(0xe9));
        assert_eq!(pos, 2);
    }
}

/// Copy whole characters and replace malformed sequences within a fixed display field.
pub fn display_prefix(input: &[u8], target: &mut [u8], clipped: bool) -> usize {
    let mut size = 0;
    for chunk in input.utf8_chunks() {
        let valid = chunk.valid();
        let mut take = valid.len().min(target.len() - size);
        while !valid.is_char_boundary(take) {
            take -= 1;
        }
        target[size..size + take].copy_from_slice(&valid.as_bytes()[..take]);
        size += take;
        if take != valid.len() {
            break;
        }
        let invalid = chunk.invalid();
        if !invalid.is_empty() {
            let tail = invalid.as_ptr_range().end == input.as_ptr_range().end;
            if clipped
                && tail
                && core::str::from_utf8(invalid)
                    .unwrap_err()
                    .error_len()
                    .is_none()
            {
                break;
            }
            if size + 3 > target.len() {
                break;
            }
            target[size..size + 3].copy_from_slice("�".as_bytes());
            size += 3;
        }
    }
    size
}

pub fn display_text_size(input: &[u8]) -> usize {
    let mut chunks = input.utf8_chunks();
    let Some(first) = chunks.next() else { return 0 };
    if first.invalid().is_empty() {
        return input.len();
    }
    let mut required = input.len() + (3 - first.invalid().len());
    for chunk in chunks {
        if !chunk.invalid().is_empty() {
            required += 3 - chunk.invalid().len();
        }
    }
    required
}

/// Replace invalid sequences with U+FFFD. If the buffer is too short, return the
/// required size and leave the original bytes intact for the caller's retry.
pub fn repair_display_text(buffer: &mut [u8], length: usize) -> usize {
    let required = display_text_size(&buffer[..length]);
    if required == length && core::str::from_utf8(&buffer[..length]).is_ok() {
        return length;
    }
    if required > buffer.len() {
        return required;
    }

    // Move the original text to the end so expansion never overwrites unread bytes.
    let mut src = required - length;
    buffer.copy_within(..length, src);
    let mut dst = 0;
    while src < required {
        let chunk = buffer[src..required].utf8_chunks().next().unwrap();
        let (valid, invalid) = (chunk.valid().len(), chunk.invalid().len());
        buffer.copy_within(src..src + valid, dst);
        dst += valid;
        if invalid != 0 {
            buffer[dst..dst + 3].copy_from_slice("�".as_bytes());
            dst += 3;
        }
        src += valid + invalid;
    }
    required
}

#[cfg(test)]
mod repair_tests {
    extern crate std;
    use super::repair_display_text;
    use std::string::String;

    #[test]
    fn replacements_match_standard_utf8_lossy_decoding() {
        for byte in 0..=255 {
            for text in [
                [b'a', byte, 0, b'z'],
                [0xf0, 0x90, 0x80, byte],
                [byte, 0xff, 0xc0, 0x80],
            ] {
                for n in 0..=text.len() {
                    let original = &text[..n];
                    let expected = String::from_utf8_lossy(original);
                    let mut buffer = [0u8; 12];
                    buffer[..n].copy_from_slice(original);
                    let required = repair_display_text(&mut buffer[..n], n);
                    assert_eq!(required, expected.len());
                    if required > n {
                        assert_eq!(&buffer[..n], original);
                        assert_eq!(repair_display_text(&mut buffer[..required], n), required);
                    }
                    assert_eq!(&buffer[..required], expected.as_bytes());
                }
            }
        }
    }
}
