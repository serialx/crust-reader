use super::{abi::*, File};
#[cfg(feature = "app-test")]
use core::{ffi::c_void, slice};
pub(super) struct Header {
    pub(super) samples: u32,
    pub(super) source_size: u32,
    pub(super) entries: u32,
    pub(super) valid: bool,
}
pub(super) fn header(file: &File, magic: u32, interval: u32) -> Header {
    let mut out = Header {
        samples: 0,
        source_size: 0,
        entries: 0,
        valid: false,
    };
    let mut raw = [0; 24];
    if !file.seek(0) || file.read(&mut raw) != 24 {
        return out;
    }
    let mut words = [0; 6];
    for (word, b) in words.iter_mut().zip(raw.as_chunks::<4>().0.iter()) {
        *word = u32::from_le_bytes([b[0], b[1], b[2], b[3]]);
    }
    if words[0] != magic || words[1] != 2 || words[2] != interval {
        return out;
    }
    out.samples = words[3];
    out.source_size = words[4];
    out.entries = words[5];
    out.valid = true;
    out
}
fn sample(file: &File, index: u32) -> Option<u32> {
    let mut b = [0; 4];
    if !file.seek((index as usize).checked_mul(4)?.checked_add(24)?) || file.read(&mut b) != 4 {
        None
    } else {
        Some(u32::from_le_bytes(b))
    }
}
fn word(file: &File, buf: &mut [u8]) -> i32 {
    if buf.is_empty() {
        return -1;
    }
    let last = buf.len() - 1;
    for (i, b) in buf[..last].iter_mut().enumerate() {
        let Some(c) = file.byte() else {
            return -1;
        };
        *b = c;
        if c == 0 {
            return i as i32;
        }
    }
    buf[last] = 0;
    while file.byte().is_some_and(|b| b > 0) {}
    last as i32
}
fn text(buf: &[u8]) -> &[u8] {
    &buf[..buf.iter().position(|b| *b == 0).unwrap_or(buf.len())]
}
fn cmp(a: &[u8], b: &[u8]) -> core::cmp::Ordering {
    a.iter()
        .map(u8::to_ascii_lowercase)
        .cmp(b.iter().map(u8::to_ascii_lowercase))
}
fn bisect(sidecar: &File, source: &File, count: u32, target: &[u8], buf: &mut [u8]) -> u32 {
    if count == 0 {
        return 0;
    }
    let mut lo = 0;
    let mut hi = count - 1;
    while lo < hi {
        let mid = lo + (hi - lo).div_ceil(2);
        let Some(at) = sample(sidecar, mid) else {
            lo = 0;
            break;
        };
        if !source.seek(at as usize) || word(source, buf) < 0 {
            lo = 0;
            break;
        }
        if cmp(text(buf), target).is_lt() {
            lo = mid;
        } else {
            hi = mid - 1;
        }
    }
    // The original final sample read keeps any bytes delivered by a short read.
    let mut raw = [0; 4];
    if (lo as usize)
        .checked_mul(4)
        .and_then(|n| n.checked_add(24))
        .is_some_and(|at| sidecar.seek(at))
    {
        let _ = sidecar.read(&mut raw);
    }
    u32::from_le_bytes(raw)
}
#[repr(C)]
#[derive(Default)]
pub struct Scan {
    samples: u32,
    entries: u32,
    position: u32,
}
#[cfg(feature = "app-test")]
/// # Safety
/// File descriptors are live, buffer holds buffer_bytes initialized writable bytes (buffer_bytes > 0), callbacks borrow their context.
#[no_mangle]
pub unsafe extern "C" fn xp_dictionary_scan(
    src: *const File,
    out: *const File,
    magic: u32,
    suffix: u32,
    buffer: *mut u8,
    buffer_bytes: usize,
    ctx: *mut c_void,
    yield_fn: Option<unsafe extern "C" fn(*mut c_void)>,
    result: *mut Scan,
) -> u8 {
    // SAFETY: the capacity oracle supplies distinct descriptors, output and scratch,
    // and its yield context stays live until the scan returns.
    unsafe {
        scan(
            &*src,
            &*out,
            magic,
            suffix,
            slice::from_raw_parts_mut(buffer, buffer_bytes),
            || {
                if let Some(f) = yield_fn {
                    f(ctx);
                }
            },
            &mut *result,
        )
    }
}

pub(super) fn scan(
    src: &File,
    out: &File,
    magic: u32,
    suffix: u32,
    buffer: &mut [u8],
    mut yield_now: impl FnMut(),
    result: &mut Scan,
) -> u8 {
    *result = Scan {
        samples: 0,
        entries: 0,
        position: 0,
    };
    let size = src.size() as u32;
    let mut ok = out.write(&[0; 24]);
    if ok {
        ok = out.write(&0u32.to_le_bytes());
        result.samples = 1;
    }
    let mut left = 0;
    let mut since = 0u32;
    while ok && result.position < size {
        let n = src.read(buffer);
        if n <= 0 {
            return XP_DICTIONARY_SCAN_READ_ERROR;
        }
        let n = n as usize;
        if n > buffer.len() || n > (size - result.position) as usize {
            return XP_DICTIONARY_SCAN_READ_ERROR;
        }
        for (i, b) in buffer[..n].iter().enumerate() {
            if !ok {
                break;
            }
            if left == 0 {
                if *b == 0 {
                    left = suffix;
                }
            } else {
                left -= 1;
                if left == 0 {
                    result.entries = result.entries.wrapping_add(1);
                    let next = result.position + i as u32 + 1;
                    if result.entries.is_multiple_of(XP_DICTIONARY_SAMPLE_INTERVAL) && next < size {
                        ok = out.write(&next.to_le_bytes());
                        result.samples = result.samples.wrapping_add(1);
                    }
                }
            }
        }
        result.position += n as u32;
        since = since.wrapping_add(n as u32);
        if since >= 65536 {
            since = 0;
            yield_now();
        }
    }
    if ok {
        let mut raw = [0; 24];
        for (dst, value) in raw.as_chunks_mut::<4>().0.iter_mut().zip([
            magic,
            2,
            XP_DICTIONARY_SAMPLE_INTERVAL,
            result.samples,
            size,
            result.entries,
        ]) {
            dst.copy_from_slice(&value.to_le_bytes());
        }
        ok = out.seek(0) && out.write(&raw);
    }
    if ok {
        XP_DICTIONARY_SCAN_OK
    } else {
        XP_DICTIONARY_SCAN_WRITE_ERROR
    }
}
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Location {
    pub(super) offset: u32,
    pub(super) size: u32,
    pub(super) found: bool,
    pub(super) read_error: bool,
}
fn be(b: &[u8]) -> u32 {
    u32::from_be_bytes([b[0], b[1], b[2], b[3]])
}
fn ordinal(
    idx: &File,
    qidx: &File,
    count: u32,
    entries: u32,
    idx_size: u32,
    ordinal: u32,
    buf: &mut [u8],
) -> Location {
    let mut result = Location::default();
    let mut start = 0;
    let mut start_ordinal = 0;
    if count > 0 {
        if entries != 0 && ordinal >= entries {
            return result;
        }
        let sample_index = (ordinal / XP_DICTIONARY_SAMPLE_INTERVAL).min(count - 1);
        if let Some(at) = sample(qidx, sample_index) {
            start = at;
            start_ordinal = sample_index * XP_DICTIONARY_SAMPLE_INTERVAL;
        }
    }
    if !idx.seek(start as usize) {
        result.offset = start;
        result.read_error = true;
        return result;
    }
    let mut suffix = [0; 8];
    for _ in start_ordinal..ordinal {
        if word(idx, buf) < 0 || idx.read(&mut suffix) != 8 || idx.tell() as u32 >= idx_size {
            return result;
        }
    }
    if idx.tell() as u32 >= idx_size || word(idx, buf) < 0 || idx.read(&mut suffix) != 8 {
        return result;
    }
    result.offset = be(&suffix[..4]);
    result.size = be(&suffix[4..]);
    result.found = true;
    result
}
pub(super) fn search(
    files: &[File; 4],
    s: &super::lifecycle::Session,
    buf: &mut [u8],
    target: &[u8],
    synonyms: bool,
    mut append: impl FnMut(&[u8], Location) -> bool,
    seek_error: impl Fn(bool, u32),
) -> bool {
    let [idx, qidx, syn, sidx] = files;
    let (source, sidecar) = if synonyms { (syn, sidx) } else { (idx, qidx) };
    let count = if synonyms { s.syn_samples } else { s.samples };
    let size = if synonyms { s.syn_size } else { s.idx_size };
    let start = bisect(sidecar, source, count, target, buf);
    if !source.seek(start as usize) {
        seek_error(synonyms, start);
        return true;
    }
    let mut failed = false;
    while (source.tell() as u32) < size {
        if word(source, buf) < 0 {
            break;
        }
        let mut raw = [0; 8];
        let n = if synonyms { 4 } else { 8 };
        if source.read(&mut raw[..n]) != n as i32 {
            break;
        }
        let order = cmp(text(buf), target);
        if order.is_gt() {
            break;
        }
        if !order.is_eq() {
            continue;
        }
        let location = if synonyms {
            ordinal(
                idx,
                qidx,
                s.samples,
                s.entries,
                s.idx_size,
                be(&raw[..4]),
                buf,
            )
        } else {
            Location {
                offset: be(&raw[..4]),
                size: be(&raw[4..]),
                found: true,
                read_error: false,
            }
        };
        if location.read_error {
            failed = true;
            seek_error(false, location.offset);
        }
        if location.found && !append(buf, location) {
            break;
        }
    }
    failed
}
/// # Safety
/// Host oracle lends writable input and disjoint output offsets.
#[cfg(feature = "app-test")]
#[no_mangle]
pub unsafe extern "C" fn xp_dictionary_clean_bounds(
    data: *mut u8,
    len: usize,
    start: *mut usize,
    end: *mut usize,
) {
    // SAFETY: the host owns the slice and both outputs for this call.
    unsafe {
        (*start, *end) = clean_bounds(slice::from_raw_parts_mut(data, len));
    }
}

pub(super) fn clean_bounds(bytes: &mut [u8]) -> (usize, usize) {
    let len = bytes.len();
    let (mut read, mut written) = (0, 0);
    while read < len {
        let begin = read;
        let Some(cp) = xp_core::utf8::next(bytes, &mut read) else {
            break;
        };
        // Retain Arabic shaddah, hamza and maddah.
        if matches!(cp, 0x591..=0x5bd | 0x5bf | 0x5c1..=0x5c2 | 0x5c4..=0x5c5 |
            0x5c7..=0x5c9 | 0xfb1e | 0x64b..=0x650 | 0x652 | 0x670)
        {
            continue;
        }
        bytes.copy_within(begin..read, written);
        written += read - begin;
    }
    let b = &mut bytes[..written];
    let mut lo = 0;
    let mut hi = b.len();
    while lo < hi {
        if b[lo] < 128 && !b[lo].is_ascii_alphanumeric() {
            lo += 1;
        } else if hi - lo >= 3 && b[lo] == 0xe2 && matches!(b[lo + 1], 0x80 | 0x81) {
            lo += 3;
        } else {
            let mut pos = lo;
            let cp = xp_core::utf8::next(b, &mut pos).unwrap_or(0);
            if xp_core::text::no_break_after(cp) {
                lo = pos;
            } else {
                break;
            }
        }
    }
    while hi > lo {
        if b[hi - 1] < 128 && !b[hi - 1].is_ascii_alphanumeric() {
            hi -= 1;
        } else if hi - lo >= 3 && b[hi - 3] == 0xe2 && matches!(b[hi - 2], 0x80 | 0x81) {
            hi -= 3;
        } else {
            let mut last = hi - 1;
            while last > lo && b[last] & 0xc0 == 0x80 {
                last -= 1;
            }
            let mut pos = last;
            let cp = xp_core::utf8::next(b, &mut pos).unwrap_or(0);
            if xp_core::text::no_break_before(cp) {
                hi = last;
            } else {
                break;
            }
        }
    }
    b[lo..hi].make_ascii_lowercase();
    (lo, hi)
}

pub(super) fn lower(bytes: &mut [u8]) -> usize {
    let len = bytes.len();
    let (mut read, mut written) = (0, 0);
    let mut changed = false;
    while read < len {
        let begin = read;
        let Some(cp) = xp_core::utf8::next(bytes, &mut read) else {
            break;
        };
        let lower = xp_core::text::lower(cp);
        let mut encoded = [0; 4];
        let count = xp_core::utf8::encode(lower, &mut encoded);
        if lower != cp && count <= read - begin {
            bytes[written..written + count].copy_from_slice(&encoded[..count]);
            written += count;
            changed = true;
        } else {
            bytes.copy_within(begin..read, written);
            written += read - begin;
        }
    }
    if changed {
        written
    } else {
        0
    }
}
// Each suffix shortens the word. Restore the replaced byte before the next
// trial so every candidate uses the original spelling, even after a miss.
pub(super) fn stems(word: &mut [u8], mut found: impl FnMut(&[u8]) -> bool) {
    let len = word.len();
    let mut trial = |word: &mut [u8], remove: usize, suffix: Option<u8>| {
        let Some(at) = len.checked_sub(remove).filter(|&at| at != 0) else {
            return false;
        };
        if let Some(c) = suffix {
            let old = core::mem::replace(&mut word[at], c);
            let hit = found(&word[..=at]);
            word[at] = old;
            hit
        } else {
            found(&word[..at])
        }
    };
    if word.ends_with(b"s") {
        if word.ends_with(b"'s") && trial(word, 2, None)
            || word.ends_with("’s".as_bytes()) && trial(word, 4, None)
            || word.ends_with(b"ies") && trial(word, 3, Some(b'y'))
            || word.ends_with(b"es") && trial(word, 2, None)
        {
            return;
        }
        trial(word, 1, None);
    } else if word.ends_with(b"ed") {
        if !trial(word, 2, None)
            && !trial(word, 1, None)
            && len >= 4
            && word[len - 3] == word[len - 4]
        {
            trial(word, 3, None);
        }
    } else if word.ends_with(b"ing")
        && !trial(word, 3, None)
        && !trial(word, 3, Some(b'e'))
        && len >= 5
        && word[len - 4] == word[len - 5]
    {
        trial(word, 4, None);
    }
}

fn offset_bits_64(mut value: &[u8]) -> bool {
    while value.first().is_some_and(|b| matches!(b, 9..=13 | 32)) {
        value = &value[1..];
    }
    if let Some(rest) = value.strip_prefix(b"+") {
        value = rest;
    }
    let mut digits = value
        .iter()
        .take_while(|byte| byte.is_ascii_digit())
        .peekable();
    while digits.peek() == Some(&&b'0') {
        digits.next();
    }
    digits.eq(b"64")
}

fn ifo_line(line: &[u8], flags: &mut u8, fixed: &mut bool) {
    let line = line.strip_suffix(b"\r").unwrap_or(line);
    let Some(eq) = line.iter().position(|&b| b == b'=') else {
        return;
    };
    let value = &line[eq + 1..];
    match &line[..eq] {
        b"idxoffsetbits" if offset_bits_64(value) => *flags |= XP_DICTIONARY_IFO_OFFSETS64,
        b"sametypesequence" if !value.is_empty() => {
            *fixed = true;
            if matches!(value, b"h" | b"x") {
                *flags |= XP_DICTIONARY_IFO_HTML;
            } else {
                *flags &= !XP_DICTIONARY_IFO_HTML;
            }
        }
        _ => {}
    }
}

/// # Safety
/// The descriptor exclusively borrows an open .ifo file at its starting position.
#[no_mangle]
pub unsafe extern "C" fn xp_dictionary_ifo(file: *const File) -> u8 {
    let file = &*file;
    const MAX_IFO_BYTES: usize = 16 * 1024;
    let mut remaining = file.size();
    if remaining == 0 || remaining > MAX_IFO_BYTES {
        return 0;
    }
    let mut flags = 0;
    let mut fixed = false;
    let mut chunk = [0; 128];
    let mut line = [0; 64];
    let mut len = 0;
    while remaining != 0 {
        let count = remaining.min(chunk.len());
        if file.read(&mut chunk[..count]) != count as i32 {
            return 0;
        }
        remaining -= count;
        for &byte in &chunk[..count] {
            if byte == b'\n' {
                ifo_line(&line[..len], &mut flags, &mut fixed);
                len = 0;
            } else if len < line.len() {
                line[len] = byte;
                len += 1;
            }
        }
    }
    ifo_line(&line[..len], &mut flags, &mut fixed);
    if !fixed {
        flags |= XP_DICTIONARY_IFO_INLINE | XP_DICTIONARY_IFO_HTML;
    }
    flags
}
