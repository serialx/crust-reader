#![forbid(unsafe_code)]
//! Pure rules of the OPDS book browser. Each function follows the native
//! code it replaced byte for byte; the firmware screen supplies storage,
//! settings and transfers.
use super::{Error, Vec};
use crate::utf8;

pub const EPUB_EXT: &[u8] = b".epub";

/// StringUtils::sanitizeFilename's default budget.
pub const FILENAME_MAX: usize = 100;

/// Filename formats in the settings order (OpdsFilenameFormat).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FilenameFormat {
    AuthorTitle = 0,
    TitleAuthor = 1,
    TitleOnly = 2,
    ServerFilename = 3,
}
impl FilenameFormat {
    pub fn from_setting(value: u8) -> Self {
        match value {
            1 => Self::TitleAuthor,
            2 => Self::TitleOnly,
            3 => Self::ServerFilename,
            _ => Self::AuthorTitle,
        }
    }
}

fn push(out: &mut Vec<u8>, bytes: &[u8]) -> Result<(), Error> {
    out.try_reserve(bytes.len())?;
    out.extend_from_slice(bytes);
    Ok(())
}

/// StringUtils::sanitizeFilename(name, maxBytes): whole UTF-8 characters
/// only, illegal path characters become '_', control characters are
/// dropped, leading and trailing spaces and dots are trimmed, and an empty
/// result becomes "book". Decoding stops at a NUL byte.
pub fn sanitize_filename(name: &[u8], max: usize, out: &mut Vec<u8>) -> Result<(), Error> {
    sanitize_filename_range(name, name.len(), max, out)
}

/// sanitizeFilenameRange: sanitize_filename over name[..end]. As native, a
/// character that starts before end is decoded whole.
pub fn sanitize_filename_range(
    name: &[u8],
    end: usize,
    max: usize,
    out: &mut Vec<u8>,
) -> Result<(), Error> {
    let start = out.len();
    let end = end.min(name.len());
    let mut at = name[..end]
        .iter()
        .position(|&c| c != b' ' && c != b'.')
        .unwrap_or(end);
    while at < end {
        let mut position = at;
        let Some(cp) = utf8::next(name, &mut position) else {
            break;
        };
        let bytes = &name[at..position];
        at = position;
        let content = out.len() - start;
        if matches!(
            cp,
            0x2f | 0x5c | 0x3a | 0x2a | 0x3f | 0x22 | 0x3c | 0x3e | 0x7c
        ) {
            if content + 1 > max {
                break;
            }
            push(out, b"_")?;
        } else if cp >= 128 || (32..127).contains(&cp) {
            if content + bytes.len() > max {
                break;
            }
            push(out, bytes)?;
        }
    }
    while out.len() > start && matches!(out[out.len() - 1], b' ' | b'.') {
        out.pop();
    }
    if out.len() == start {
        push(out, b"book")?;
    }
    Ok(())
}

/// StringUtils::sanitizeFilenamePreservingExtension: a conventional
/// extension (2 to 16 bytes with the dot, ASCII letters and digits, not at
/// the start) is kept as is and the stem gets the rest of the budget.
pub fn sanitize_filename_preserving_extension(
    name: &[u8],
    max: usize,
    out: &mut Vec<u8>,
) -> Result<(), Error> {
    const MAX_EXTENSION: usize = 16;
    let Some(dot) = name.iter().rposition(|&c| c == b'.') else {
        return sanitize_filename(name, max, out);
    };
    let extension = name.len() - dot;
    let conventional = dot != 0
        && (2..=MAX_EXTENSION).contains(&extension)
        && name[dot + 1..].iter().all(u8::is_ascii_alphanumeric);
    if !conventional || extension >= max {
        return sanitize_filename(name, max, out);
    }
    sanitize_filename_range(name, dot, max - extension, out)?;
    push(out, &name[dot..])
}

/// opdsBookFilename: "<base>.epub" with the base sanitized to 100 bytes.
pub fn book_filename(
    author: &[u8],
    title: &[u8],
    format: FilenameFormat,
    out: &mut Vec<u8>,
) -> Result<(), Error> {
    let mut base = Vec::new();
    let parts: [&[u8]; 3] = match format {
        FilenameFormat::TitleAuthor if !author.is_empty() => [title, b" - ", author],
        FilenameFormat::TitleAuthor | FilenameFormat::TitleOnly => [title, b"", b""],
        _ if author.is_empty() => [title, b"", b""],
        _ => [author, b" - ", title],
    };
    for part in parts {
        push(&mut base, part)?;
    }
    sanitize_filename(&base, FILENAME_MAX, out)?;
    push(out, EPUB_EXT)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Decode {
    None,
    Quoted,
    Percent,
}

fn hex(c: u8) -> Option<u8> {
    match c {
        b'0'..=b'9' => Some(c - b'0'),
        b'a'..=b'f' => Some(c - b'a' + 10),
        b'A'..=b'F' => Some(c - b'A' + 10),
        _ => None,
    }
}

fn epub_ext(name: &[u8]) -> bool {
    name.len() >= EPUB_EXT.len()
        && name[name.len() - EPUB_EXT.len()..].eq_ignore_ascii_case(EPUB_EXT)
}

/// finishName in OpdsFilename.cpp. Returns false when nothing usable
/// remains; the native function returned an empty string then.
fn finish_name(
    raw: &[u8],
    decode: Decode,
    require_epub: bool,
    out: &mut Vec<u8>,
) -> Result<bool, Error> {
    let mut name = Vec::new();
    let mut i = 0;
    while i < raw.len() {
        let mut c = raw[i];
        if decode == Decode::Quoted && c == b'\\' && i + 1 < raw.len() {
            i += 1;
            c = raw[i];
        } else if decode == Decode::Percent && c == b'%' && raw.len() - i > 2 {
            if let (Some(hi), Some(lo)) = (hex(raw[i + 1]), hex(raw[i + 2])) {
                c = (hi << 4) | lo;
                i += 2;
            }
        }
        if c == b'/' || c == b'\\' {
            name.clear();
        } else {
            push(&mut name, &[c])?;
        }
        i += 1;
    }
    if epub_ext(&name) {
        name.truncate(name.len() - EPUB_EXT.len());
    } else if require_epub {
        return Ok(false);
    }
    // strspn(name.c_str(), " .") reaches size() only without a NUL.
    if name.iter().all(|&c| c == b' ' || c == b'.') {
        return Ok(false);
    }
    sanitize_filename(&name, FILENAME_MAX, out)?;
    push(out, EPUB_EXT)?;
    Ok(true)
}

fn blank(c: u8) -> bool {
    c == b' ' || c == b'\t'
}

fn find(bytes: &[u8], from: usize, c: u8) -> Option<usize> {
    bytes[from..].iter().position(|&b| b == c).map(|p| p + from)
}

/// opdsServerFilename: Content-Disposition filename* (RFC 5987) wins over
/// filename; otherwise the URL's last path segment when it names an EPUB.
/// Returns false for "no usable name". C string semantics: the header ends
/// at its first NUL.
pub fn server_filename(disposition: &[u8], url: &[u8], out: &mut Vec<u8>) -> Result<bool, Error> {
    let header = &disposition[..disposition
        .iter()
        .position(|&c| c == 0)
        .unwrap_or(disposition.len())];
    let mut ext: Option<&[u8]> = None;
    let mut plain: Option<(&[u8], bool)> = None;
    let mut p = find(header, 0, b';');
    while let Some(semicolon) = p {
        let mut name = semicolon + 1;
        let Some(eq) = find(header, name, b'=') else {
            break;
        };
        while name < header.len() && blank(header[name]) {
            name += 1;
        }
        let mut name_end = eq;
        while name_end > name && blank(header[name_end - 1]) {
            name_end -= 1;
        }
        let mut v = eq + 1;
        while v < header.len() && blank(header[v]) {
            v += 1;
        }
        let quoted = header.get(v) == Some(&b'"');
        let v_end;
        if quoted {
            v += 1;
            let mut e = v;
            while e < header.len() && header[e] != b'"' {
                if header[e] == b'\\' && e + 1 < header.len() {
                    e += 1;
                }
                e += 1;
            }
            v_end = e;
            p = find(header, v_end.min(header.len()), b';');
        } else {
            p = find(header, v, b';');
            // Without another ';' the value runs to size(), past any NUL.
            let mut e = p.unwrap_or(disposition.len());
            while e > v && blank(disposition[e - 1]) {
                e -= 1;
            }
            v_end = e;
        }
        // A name that starts past its '=' (all blanks) has no length.
        let key = if name <= name_end {
            &header[name..name_end]
        } else {
            &[][..]
        };
        let value = &disposition[v.min(v_end)..v_end];
        if key.len() == 9 && key.eq_ignore_ascii_case(b"filename*") {
            if let Some(q1) = value.iter().position(|&c| c == b'\'') {
                if let Some(q2) = find(value, q1 + 1, b'\'') {
                    ext = Some(&value[q2 + 1..]);
                }
            }
        } else if key.len() == 8 && key.eq_ignore_ascii_case(b"filename") {
            plain = Some((value, quoted));
        }
    }
    let start = out.len();
    if let Some(raw) = ext {
        if finish_name(raw, Decode::Percent, false, out)? {
            return Ok(true);
        }
        out.truncate(start);
    }
    if let Some((raw, quoted)) = plain {
        let decode = if quoted { Decode::Quoted } else { Decode::None };
        if finish_name(raw, decode, false, out)? {
            return Ok(true);
        }
        out.truncate(start);
    }
    let url = &url[..url.iter().position(|&c| c == 0).unwrap_or(url.len())];
    let end = url
        .iter()
        .position(|&c| c == b'?' || c == b'#')
        .unwrap_or(url.len());
    let path = match url.windows(3).position(|w| w == b"://") {
        Some(scheme) => find(url, scheme + 3, b'/'),
        None => Some(0),
    };
    if !path.is_some_and(|p| p < end) {
        return Ok(false);
    }
    let mut seg = end;
    while seg > 0 && url[seg - 1] != b'/' {
        seg -= 1;
    }
    finish_name(&url[seg..end], Decode::Percent, true, out)
}

/// What a failed feed should say (OpdsFeedError.h plus the browser's mapping).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FeedFailure {
    Unreachable,
    Unauthorized,
    Redirected,
    ServerError,
    Other,
}
pub fn classify_feed_failure(status: i32, redirected: bool) -> FeedFailure {
    if status <= 0 {
        FeedFailure::Unreachable
    } else if status == 401 {
        if redirected {
            FeedFailure::Redirected
        } else {
            FeedFailure::Unauthorized
        }
    } else if status >= 500 {
        FeedFailure::ServerError
    } else {
        FeedFailure::Other
    }
}

/// uiAcceptLanguage: the primary subtag of the UI language code, lower
/// case, with an English fallback.
pub fn accept_language(code: &[u8], out: &mut Vec<u8>) -> Result<(), Error> {
    let start = out.len();
    for &c in code.iter().take_while(|&&c| c != 0 && c != b'_') {
        push(out, &[c.to_ascii_lowercase_upper_only()])?;
    }
    if out.len() == start || &out[start..] == b"en" {
        out.truncate(start);
        return push(out, b"en");
    }
    push(out, b",en;q=0.8")
}

trait UpperOnly {
    fn to_ascii_lowercase_upper_only(self) -> u8;
}
impl UpperOnly for u8 {
    // (*p >= 'A' && *p <= 'Z') ? *p + 32 : *p
    fn to_ascii_lowercase_upper_only(self) -> u8 {
        if self.is_ascii_uppercase() {
            self + 32
        } else {
            self
        }
    }
}

/// The details page's acquire button (acquireLabel).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Acquire {
    Buy,
    Download,
    PlaceHold,
    Borrow,
}
pub fn acquire_label(
    purchase: bool,
    indirect: bool,
    state: &[u8],
    copies_available: i32,
    copies_total: i32,
) -> Acquire {
    if purchase {
        return Acquire::Buy;
    }
    if !indirect {
        return Acquire::Download;
    }
    let no_copies = state == b"unavailable" || (copies_available == 0 && copies_total > 0);
    if no_copies {
        Acquire::PlaceHold
    } else {
        Acquire::Borrow
    }
}

/// The wrapped content key from /unlock ({content_key: {epk, iv, ct, tag},
/// expires}). Each value keeps at most 128 bytes, as the native parser did.
#[derive(Default)]
pub struct WrappedKey {
    pub epk: Vec<u8>,
    pub iv: Vec<u8>,
    pub ct: Vec<u8>,
    pub tag: Vec<u8>,
}

/// Case-sensitive copy of the 15-byte key buffer rule: keys longer than 15
/// bytes are truncated before comparison, exactly like the native char[16].
pub fn unlock_key(key: &[u8]) -> &[u8] {
    &key[..key.len().min(15)]
}

/// The decimal prefix strtoll would read, saturating like strtoll.
pub fn strtoll(value: &[u8]) -> i64 {
    let mut i = 0;
    while i < value.len() && matches!(value[i], b' ' | b'\t' | b'\n' | b'\r' | 0x0b | 0x0c) {
        i += 1;
    }
    let mut negative = false;
    if i < value.len() && (value[i] == b'+' || value[i] == b'-') {
        negative = value[i] == b'-';
        i += 1;
    }
    let mut n: i64 = 0;
    let mut overflow = false;
    while i < value.len() && value[i].is_ascii_digit() {
        let d = i64::from(value[i] - b'0');
        match n.checked_mul(10).and_then(|m| {
            if negative {
                m.checked_sub(d)
            } else {
                m.checked_add(d)
            }
        }) {
            Some(v) => n = v,
            None => {
                overflow = true;
                break;
            }
        }
        i += 1;
    }
    if overflow {
        if negative {
            i64::MIN
        } else {
            i64::MAX
        }
    } else {
        n
    }
}

struct Unlock {
    pending: [u8; 15],
    pending_len: usize,
    key: WrappedKey,
    expires: i64,
    failed: bool,
}
impl Unlock {
    fn pending(&self) -> &[u8] {
        let key = &self.pending[..self.pending_len];
        key.split(|&c| c == 0).next().unwrap_or_default()
    }
}
impl super::json::sax::Events for Unlock {
    fn open(&mut self, _: bool) {}
    fn close(&mut self, _: bool) -> Result<(), Error> {
        Ok(())
    }
    fn token(&mut self, kind: crate::json::reader::Kind, bytes: &[u8]) -> Result<(), Error> {
        use crate::json::reader::Kind;
        match kind {
            Kind::Key => {
                let key = unlock_key(bytes);
                self.pending[..key.len()].copy_from_slice(key);
                self.pending_len = key.len();
            }
            Kind::String => {
                let value = &bytes[..bytes.len().min(128)];
                let slot = match self.pending() {
                    b"epk" => &mut self.key.epk,
                    b"iv" => &mut self.key.iv,
                    b"ct" => &mut self.key.ct,
                    b"tag" => &mut self.key.tag,
                    _ => return Ok(()),
                };
                slot.clear();
                if slot.try_reserve(value.len()).is_err() {
                    self.failed = true;
                    return Err(Error::Allocation);
                }
                slot.extend_from_slice(value);
            }
            Kind::Number if self.pending() == b"expires" => self.expires = strtoll(bytes),
            _ => {}
        }
        Ok(())
    }
}

/// parseUnlockResponse: the four wrapped-key fields (each at most 128
/// bytes) and a positive expiry, or zero. None when the parser reported an
/// error or a field is missing. An unfinished document is not an error,
/// as the native parser was never finished.
pub fn parse_unlock(response: &[u8]) -> Option<(WrappedKey, i64)> {
    let mut state = Unlock {
        pending: [0; 15],
        pending_len: 0,
        key: WrappedKey::default(),
        expires: 0,
        failed: false,
    };
    let mut sax = super::json::sax::Sax::default();
    if sax.write(response, &mut state).is_err() || state.failed {
        return None;
    }
    let key = state.key;
    if key.epk.is_empty() || key.iv.is_empty() || key.ct.is_empty() || key.tag.is_empty() {
        return None;
    }
    Some((key, state.expires.max(0)))
}

struct Strings<F>(F);
impl<F: FnMut(bool, &[u8])> super::json::sax::Events for Strings<F> {
    fn open(&mut self, _: bool) {}
    fn close(&mut self, _: bool) -> Result<(), Error> {
        Ok(())
    }
    fn token(&mut self, kind: crate::json::reader::Kind, bytes: &[u8]) -> Result<(), Error> {
        use crate::json::reader::Kind;
        match kind {
            Kind::Key => (self.0)(true, bytes),
            Kind::String => (self.0)(false, bytes),
            _ => {}
        }
        Ok(())
    }
}

/// StreamingJsonParser fed once with key and string callbacks, as the LCP
/// enrolment parse did. True when the parser reported no error.
pub fn json_strings(input: &[u8], f: impl FnMut(bool, &[u8])) -> bool {
    let mut sax = super::json::sax::Sax::default();
    sax.write(input, &mut Strings(f)).is_ok()
}

/// snprintf(buffer, capacity, format, ...) for formats that use only %d,
/// %u and %%. Writes at most capacity - 1 bytes and returns the length the
/// whole text would have had.
pub fn format_numbers(
    format: &[u8],
    values: &[i64],
    capacity: usize,
    out: &mut Vec<u8>,
) -> Result<usize, Error> {
    let mut length = 0;
    let mut next = 0;
    let mut emit = |bytes: &[u8], out: &mut Vec<u8>| -> Result<(), Error> {
        let room = capacity.saturating_sub(1).saturating_sub(length);
        push(out, &bytes[..bytes.len().min(room)])?;
        length += bytes.len();
        Ok(())
    };
    let mut i = 0;
    while i < format.len() && format[i] != 0 {
        let c = format[i];
        if c == b'%' && i + 1 < format.len() {
            match format[i + 1] {
                b'%' => {
                    emit(b"%", out)?;
                    i += 2;
                    continue;
                }
                b'd' | b'u' => {
                    let value = values.get(next).copied().unwrap_or(0);
                    next += 1;
                    let mut digits = [0u8; 24];
                    let mut n = value.unsigned_abs();
                    let mut at = digits.len();
                    loop {
                        at -= 1;
                        digits[at] = b'0' + (n % 10) as u8;
                        n /= 10;
                        if n == 0 {
                            break;
                        }
                    }
                    if value < 0 {
                        at -= 1;
                        digits[at] = b'-';
                    }
                    emit(&digits[at..], out)?;
                    i += 2;
                    continue;
                }
                _ => {}
            }
        }
        emit(&[c], out)?;
        i += 1;
    }
    Ok(length)
}

#[cfg(test)]
mod tests {
    use super::*;
    extern crate std;
    use std::vec;

    fn book(author: &str, title: &str, f: FilenameFormat) -> std::string::String {
        let mut out = vec![];
        book_filename(author.as_bytes(), title.as_bytes(), f, &mut out).unwrap();
        std::string::String::from_utf8(out).unwrap()
    }
    fn server(d: &str, url: &str) -> std::string::String {
        let mut out = vec![];
        let ok = server_filename(d.as_bytes(), url.as_bytes(), &mut out).unwrap();
        assert_eq!(ok, !out.is_empty());
        std::string::String::from_utf8(out).unwrap()
    }
    fn keep(name: &[u8], max: usize) -> std::vec::Vec<u8> {
        let mut out = vec![];
        sanitize_filename_preserving_extension(name, max, &mut out).unwrap();
        out
    }

    // test/opds_filename/OpdsFilenameTest.cpp PluginFilename cases.
    #[test]
    fn plugin_filenames_keep_the_extension() {
        let name = b"Shadow Divers (Robert Kurson) (z-library.sk, 1lib.sk, z-lib.sk).epub";
        assert_eq!(keep(name, FILENAME_MAX), name);
        let long = [&[b'a'; 200][..], b".epub"].concat();
        assert_eq!(
            keep(&long, FILENAME_MAX),
            [&[b'a'; 95][..], b".epub"].concat()
        );
        let wide = [&b"\xC3\xA9".repeat(20)[..], b".epub"].concat();
        assert_eq!(keep(&wide, 20), [&wide[..14], b".epub"].concat());
    }

    // sanitizeFilenamePreservingExtension falls back to sanitizeFilename.
    #[test]
    fn unconventional_extensions_are_sanitized_whole() {
        assert_eq!(keep(b".epub", FILENAME_MAX), b"epub");
        assert_eq!(keep(b"a.e", FILENAME_MAX), b"a.e");
        assert_eq!(keep(b"a.", FILENAME_MAX), b"a");
        assert_eq!(keep(b"a.e-b", FILENAME_MAX), b"a.e-b");
        assert_eq!(keep(b"a:b.ep?b", FILENAME_MAX), b"a_b.ep_b");
        assert_eq!(keep(b"abc.epub", 5), b"abc.e");
        assert_eq!(keep(b"a:b. .epub", FILENAME_MAX), b"a_b.epub");
        assert_eq!(keep(b"..epub", FILENAME_MAX), b"book.epub");
    }

    #[test]
    fn book_names_follow_the_format() {
        assert_eq!(book("A", "T", FilenameFormat::AuthorTitle), "A - T.epub");
        assert_eq!(book("", "T", FilenameFormat::AuthorTitle), "T.epub");
        assert_eq!(book("A", "T", FilenameFormat::TitleAuthor), "T - A.epub");
        assert_eq!(book("", "T", FilenameFormat::TitleAuthor), "T.epub");
        assert_eq!(book("A", "T", FilenameFormat::TitleOnly), "T.epub");
        assert_eq!(book("A", "T", FilenameFormat::ServerFilename), "A - T.epub");
        assert_eq!(book("", "", FilenameFormat::TitleOnly), "book.epub");
        assert_eq!(
            book("", " ..a/b:c*? ..", FilenameFormat::TitleOnly),
            "a_b_c__.epub"
        );
        assert_eq!(book("", "x\u{1}\ty", FilenameFormat::TitleOnly), "xy.epub");
        let long = "é".repeat(60);
        assert_eq!(
            book("", &long, FilenameFormat::TitleOnly),
            "é".repeat(50) + ".epub"
        );
    }

    #[test]
    fn server_names_prefer_the_extended_parameter() {
        assert_eq!(server("attachment; filename=\"a.epub\"", ""), "a.epub");
        assert_eq!(
            server(
                "attachment; filename=\"a.epub\"; filename*=UTF-8''b%20c.EPUB",
                ""
            ),
            "b c.epub"
        );
        assert_eq!(
            server("attachment; filename=\"x\\\"y\"", ""),
            "x\"y.epub".replace('"', "_")
        );
        assert_eq!(server("attachment; filename=../../e.epub", ""), "e.epub");
        assert_eq!(server("attachment; filename= .. ", ""), "");
        assert_eq!(server("", "https://h/p/book%201.epub?x=1"), "book 1.epub");
        assert_eq!(server("", "https://h/p/book"), "");
        assert_eq!(server("", "https://h"), "");
        assert_eq!(server("inline", "rel/x.epub#f"), "x.epub");
    }

    #[test]
    fn languages_and_failures() {
        let lang = |c: &str| {
            let mut out = vec![];
            accept_language(c.as_bytes(), &mut out).unwrap();
            std::string::String::from_utf8(out).unwrap()
        };
        assert_eq!(lang("EN"), "en");
        assert_eq!(lang("FR"), "fr,en;q=0.8");
        assert_eq!(lang("PT_BR"), "pt,en;q=0.8");
        assert_eq!(lang(""), "en");
        assert_eq!(classify_feed_failure(0, false), FeedFailure::Unreachable);
        assert_eq!(classify_feed_failure(401, true), FeedFailure::Redirected);
        assert_eq!(classify_feed_failure(530, false), FeedFailure::ServerError);
        assert_eq!(classify_feed_failure(404, true), FeedFailure::Other);
        assert_eq!(acquire_label(false, true, b"", 0, 3), Acquire::PlaceHold);
        assert_eq!(
            acquire_label(false, true, b"available", 1, 3),
            Acquire::Borrow
        );
        assert_eq!(strtoll(b" 1700000000x"), 1_700_000_000);
        assert_eq!(strtoll(b"99999999999999999999"), i64::MAX);
    }

    #[test]
    fn unlock_answers_and_number_formats() {
        let (key, expires) = parse_unlock(
            br#"{"content_key":{"epk":"A","iv":"B","ct":"C","tag":"D"},"expires":1700000000}"#,
        )
        .unwrap();
        assert_eq!(
            (&key.epk[..], &key.iv[..], &key.ct[..], &key.tag[..]),
            (&b"A"[..], &b"B"[..], &b"C"[..], &b"D"[..])
        );
        assert_eq!(expires, 1700000000);
        let (_, expires) =
            parse_unlock(br#"{"epk":"A","iv":"B","ct":"C","tag":"D","expires":-5"#).unwrap();
        assert_eq!(expires, 0);
        assert!(parse_unlock(br#"{"epk":"A","iv":"B","ct":"C"}"#).is_none());
        let long = "x".repeat(200);
        let doc = std::format!(r#"{{"epk":"{long}","iv":"B","ct":"C","tag":"D"}}"#);
        assert_eq!(parse_unlock(doc.as_bytes()).unwrap().0.epk.len(), 128);
        let doc = br#"{"epkxxxxxxxxxxxxxxxx":"A","iv":"B","ct":"C","tag":"D"}"#;
        assert!(parse_unlock(doc).is_none());

        let mut out = vec![];
        assert_eq!(
            format_numbers(b"%d of %d copies", &[2, 10], 64, &mut out).unwrap(),
            14
        );
        assert_eq!(out, b"2 of 10 copies");
        out.clear();
        assert_eq!(format_numbers(b"#%d 100%%", &[-3], 6, &mut out).unwrap(), 8);
        assert_eq!(out, b"#-3 1");
    }

    /// The cases of test/opds_filename and test/opds_feed_error, which now
    /// keep the retired native functions as their reference.
    #[test]
    fn native_filename_and_feed_cases() {
        use FilenameFormat::*;
        assert_eq!(
            book("J. Doe", "My Book", AuthorTitle),
            "J. Doe - My Book.epub"
        );
        assert_eq!(
            book("J. Doe", "My Book", TitleAuthor),
            "My Book - J. Doe.epub"
        );
        assert_eq!(book("J. Doe", "My Book", TitleOnly), "My Book.epub");
        for f in [AuthorTitle, TitleAuthor, TitleOnly] {
            assert_eq!(book("", "My Book", f), "My Book.epub");
        }
        assert_eq!(book("A/B", "C:D*E?", AuthorTitle), "A_B - C_D_E_.epub");
        assert_eq!(book("", "", AuthorTitle), "book.epub");
        assert_eq!(book("", "", TitleOnly), "book.epub");
        assert_eq!(
            book("", &"a".repeat(200), TitleOnly),
            "a".repeat(100) + ".epub"
        );
        assert_eq!(
            book("J. Doe", "My Book", FilenameFormat::from_setting(99)),
            "J. Doe - My Book.epub"
        );
        assert_eq!(
            book("J. Doe", "My Book", ServerFilename),
            "J. Doe - My Book.epub"
        );

        assert_eq!(
            server("attachment; filename=\"My Book.epub\"", ""),
            "My Book.epub"
        );
        assert_eq!(
            server("attachment; FileName=book_42.epub; size=1234", ""),
            "book_42.epub"
        );
        assert_eq!(
            server(
                "attachment; filename=\"fallback.epub\"; filename*=UTF-8''%E2%82%AC%20rates.epub",
                ""
            ),
            "\u{20ac} rates.epub"
        );
        assert_eq!(
            server("attachment; filename*=UTF-8'en'Caf%C3%A9.epub", ""),
            "Caf\u{e9}.epub"
        );
        assert_eq!(
            server("attachment; filename=\"100%25 done.epub\"", ""),
            "100%25 done.epub"
        );
        assert_eq!(
            server("attachment; filename=\"A \\\"B\\\"; C.epub\"", ""),
            "A _B_; C.epub"
        );
        assert_eq!(
            server("attachment; filename=\"Some Book\"", ""),
            "Some Book.epub"
        );
        assert_eq!(
            server("attachment; filename=\"Some Book.EPUB\"", ""),
            "Some Book.epub"
        );
        assert_eq!(
            server("attachment; filename=\"Some Book.kepub.epub\"", ""),
            "Some Book.kepub.epub"
        );
        assert_eq!(
            server("attachment; filename=\"../../etc/My Book.epub\"", ""),
            "My Book.epub"
        );
        assert_eq!(
            server("attachment; filename=\"C:\\\\books\\\\My Book.epub\"", ""),
            "My Book.epub"
        );
        assert_eq!(
            server("attachment; filename=\"A:B*C?.epub\"", ""),
            "A_B_C_.epub"
        );
        assert_eq!(server("attachment; filename=\"...\"", ""), "");
        assert_eq!(server("attachment; filename=\".epub\"", ""), "");
        assert_eq!(server("attachment", ""), "");
        assert_eq!(server("", ""), "");
        assert_eq!(
            server("", "https://example.com/books/My%20Book.epub?token=abc#x"),
            "My Book.epub"
        );
        assert_eq!(server("", "https://example.com/download/42/epub/42"), "");
        assert_eq!(server("", "https://example.com"), "");
        assert_eq!(server("", "https://example.com/"), "");
        assert_eq!(
            server("", "https://example.com/books/Novel%2Eepub"),
            "Novel.epub"
        );
        assert_eq!(
            server(
                "inline; filename=\"Header.epub\"",
                "https://example.com/Url.epub"
            ),
            "Header.epub"
        );
        assert_eq!(
            server(
                "attachment; filename=\"...\"",
                "https://example.com/Url.epub"
            ),
            "Url.epub"
        );
        assert_eq!(
            server("attachment; filename*=UTF-8''Bad%00Name.epub", ""),
            "Bad.epub"
        );
        assert_eq!(
            server("", "https://example.com/Bad%00Name.epub"),
            "Bad.epub"
        );
        let long = std::format!("attachment; filename=\"{}.epub\"", "a".repeat(200));
        assert_eq!(server(&long, ""), "a".repeat(100) + ".epub");

        use FeedFailure::*;
        let cases = [
            (0, false, Unreachable),
            (-1, false, Unreachable),
            (401, false, Unauthorized),
            (403, false, Other),
            (401, true, Redirected),
            (530, true, ServerError),
            (404, true, Other),
            (0, true, Unreachable),
            (500, false, ServerError),
            (502, false, ServerError),
            (530, false, ServerError),
            (599, false, ServerError),
            (200, false, Other),
            (301, false, Other),
            (400, false, Other),
            (404, false, Other),
            (499, false, Other),
        ];
        for (status, redirected, expected) in cases {
            assert_eq!(
                classify_feed_failure(status, redirected),
                expected,
                "{status} {redirected}"
            );
        }
    }
}
