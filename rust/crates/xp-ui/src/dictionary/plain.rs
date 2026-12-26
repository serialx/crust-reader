#![forbid(unsafe_code)]
//! Plain definition layout. Each line borrows one span of the compacted slot text.
use xp_core::utf8::fitting_prefix;
const TOKEN_LIMIT: usize = 191;
const HEADWORD: u8 = 1;

pub fn tag_start(tag: &[u8]) -> bool {
    tag.get(1)
        .is_some_and(|&first| first.is_ascii_alphabetic() || matches!(first, b'/' | b'!' | b'?'))
}

pub fn tag_end(tag: &[u8]) -> Option<usize> {
    if !tag_start(tag) {
        return None;
    }
    if tag.starts_with(b"<!--") {
        return tag[4..].windows(3).position(|w| w == b"-->").map(|i| i + 6);
    }
    let mut quote = 0;
    for (i, &b) in tag.iter().enumerate().skip(1) {
        if quote != 0 {
            if b == quote {
                quote = 0;
            }
        } else if matches!(b, b'"' | b'\'') {
            quote = b;
        } else if b == b'>' {
            return Some(i);
        }
    }
    None
}

fn separator(mut tag: &[u8]) -> (usize, bool) {
    let mut closing = false;
    while let Some((&c, rest)) = tag.split_first() {
        if c == b'/' {
            closing = true;
        } else if !matches!(c, b' ' | 9..=13) {
            break;
        }
        tag = rest;
    }
    let len = tag.iter().take_while(|c| c.is_ascii_alphanumeric()).count();
    let name = &tag[..len];
    if matches!(name, [b'h' | b'H', b'1'..=b'6']) {
        return (1, !closing);
    }
    if name.eq_ignore_ascii_case(b"p") || name.eq_ignore_ascii_case(b"hr") {
        return (2, false);
    }
    let line = [b"br".as_slice(), b"div", b"li", b"tr"]
        .iter()
        .any(|n| name.eq_ignore_ascii_case(n));
    (usize::from(line), false)
}

fn numeric<'a>(entity: &[u8], scratch: &'a mut [u8; 4]) -> Option<&'a [u8]> {
    let mut digits = entity.strip_prefix(b"&#")?.strip_suffix(b";")?;
    let base = if matches!(digits.first(), Some(b'x' | b'X')) {
        digits = &digits[1..];
        16
    } else {
        10
    };
    if digits.is_empty() {
        return None;
    }
    let mut value = 0;
    for &c in digits {
        value = value * base + (c as char).to_digit(base)?;
        if value > 0x10ffff {
            return None;
        }
    }
    // The native converter consumed zero and surrogate entities without output.
    Some(match char::from_u32(value) {
        None | Some('\0') => &[],
        Some(c) => c.encode_utf8(scratch).as_bytes(),
    })
}

fn line_break(bytes: &mut [u8], mut n: usize, count: usize) -> usize {
    while n > 0 && bytes[n - 1] == b' ' {
        n -= 1;
    }
    if n == 0 {
        return n;
    }
    let mut start = n;
    while start > 0 && bytes[start - 1] == b'\n' {
        start -= 1;
    }
    while n < start + count {
        bytes[n] = b'\n';
        n += 1;
    }
    n
}

/// Compact HTML in place. Each replacement fits in the bytes already consumed.
#[inline(never)]
pub fn compact(bytes: &mut [u8], named: fn(&[u8]) -> Option<&'static [u8]>) -> usize {
    compact_marked(bytes, HEADWORD, named)
}

pub fn compact_marked(
    bytes: &mut [u8],
    marker: u8,
    named: fn(&[u8]) -> Option<&'static [u8]>,
) -> usize {
    let (mut i, mut n) = (0, 0);
    while i < bytes.len() {
        let c = bytes[i];
        if c == b'<' {
            if let Some(end) = tag_end(&bytes[i..]) {
                let (count, heading) = separator(&bytes[i + 1..i + end]);
                if count != 0 {
                    n = line_break(bytes, n, count);
                }
                if heading {
                    bytes[n] = marker;
                    n += 1;
                }
                i += end + 1;
                continue;
            }
        } else if c == b'&' {
            let mut scratch = [0; 4];
            if let Some(end) = bytes[i..].iter().take(17).position(|&b| b == b';') {
                let entity = &bytes[i..=i + end];
                if let Some(value) = named(entity)
                    .filter(|v| v.len() <= entity.len())
                    .or_else(|| numeric(entity, &mut scratch))
                {
                    bytes[n..n + value.len()].copy_from_slice(value);
                    n += value.len();
                    i += end + 1;
                    continue;
                }
            }
        }
        i += 1;
        match c {
            b'\r' | b'\t' => {
                if n > 0 && !matches!(bytes[n - 1], b' ' | b'\n') {
                    bytes[n] = b' ';
                    n += 1;
                }
            }
            b'\n' => n = line_break(bytes, n, 1),
            _ => {
                bytes[n] = c;
                n += 1;
            }
        }
    }
    while n > 0 && matches!(bytes[n - 1], b' ' | b'\n') {
        n -= 1;
    }
    n
}

/// Measure and emit (offset, byte length, bold) spans, stopping on allocation failure.
pub fn wrap(
    text: &[u8],
    max: i32,
    space: i32,
    measure: impl Fn(&[u8], bool) -> i32,
    mut push: impl FnMut(usize, usize, bool) -> bool,
) -> bool {
    let (mut start, mut end, mut width, mut bold) = (0, 0, 0, false);
    let mut i = 0;
    while i < text.len() {
        match text[i] {
            HEADWORD if i == start => {
                i += 1;
                start = i;
                end = i;
                bold = true;
                continue;
            }
            b'\n' => {
                if !push(start, end - start, bold) {
                    return false;
                }
                i += 1;
                start = i;
                end = i;
                width = 0;
                bold = false;
                continue;
            }
            b' ' | b'\t' | b'\r' => {
                i += 1;
                continue;
            }
            _ => {}
        }
        let token = i;
        while i < text.len()
            && i - token < TOKEN_LIMIT
            && !matches!(text[i], b' ' | b'\t' | b'\r' | b'\n')
        {
            i += 1;
        }
        while i - token > 1 && i < text.len() && text[i] & 0xc0 == 0x80 {
            i -= 1;
        }
        // Measure before flushing: a word that spills from a heading retains
        // its measured width, but the next line is drawn in regular weight.
        let word = measure(&text[token..i], bold);
        if start == end {
            start = token;
            width = word;
        } else if width + space + word <= max && i - start <= u16::MAX as usize {
            width += space + word;
        } else {
            if !push(start, end - start, bold) {
                return false;
            }
            start = token;
            width = word;
            bold = false;
        }
        end = i;
        while width > max && end - start > 1 {
            let fit = fitting_prefix(&text[start..end], true, |prefix| {
                measure(prefix, bold) <= max
            });
            if !push(start, fit, bold) {
                return false;
            }
            start += fit;
            bold = false;
            width = measure(&text[start..end], bold);
        }
    }
    end == start || push(start, end - start, bold)
}

/// Details displays the compacted fallback as one paragraph, including heading gaps.
pub fn preview(bytes: &mut [u8], named: fn(&[u8]) -> Option<&'static [u8]>) -> usize {
    let n = compact(bytes, named);
    for byte in &mut bytes[..n] {
        if matches!(*byte, b'\n' | HEADWORD) {
            *byte = b' ';
        }
    }
    n
}
