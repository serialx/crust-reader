#![forbid(unsafe_code)]
//! SecureHttpClient::begin and resolveUrl. In particular, a reference is
//! joined to the path's parent without normalizing dot segments.
use super::{extend, Error, Vec};

fn scheme_end(s: &[u8]) -> Option<usize> {
    s.windows(3).position(|w| w == b"://")
}

pub(super) struct Url<'a> {
    scheme: &'static [u8],
    host: &'a [u8],
    port: Option<u16>,
    path: &'a [u8],
}

pub(super) fn parse(url: &[u8]) -> Option<Url<'_>> {
    let end = scheme_end(url)?;
    let (scheme, default): (&[u8], _) = if url[..end].eq_ignore_ascii_case(b"https") {
        (b"https", 443)
    } else if url[..end].eq_ignore_ascii_case(b"http") {
        (b"http", 80)
    } else {
        return None;
    };
    let rest = &url[end + 3..];
    let (authority, path) = rest.split_at(
        rest.iter()
            .position(|b| b"/?#".contains(b))
            .unwrap_or(rest.len()),
    );
    let host_port = authority.rsplit(|&c| c == b'@').next()?;
    let (host, port) = if let Some(i) = host_port.iter().rposition(|&c| c == b':') {
        let digits = &host_port[i + 1..];
        if digits.len() > 5 || !digits.iter().all(u8::is_ascii_digit) {
            return None;
        }
        let port = core::str::from_utf8(digits).ok()?.parse::<u16>().ok()?;
        if port == 0 {
            return None;
        }
        (&host_port[..i], (port != default).then_some(port))
    } else {
        (host_port, None)
    };
    let path = path.split(|&b| matches!(b, b'?' | b'#')).next()?;
    (!host.is_empty()).then_some(Url {
        scheme,
        host,
        port,
        path,
    })
}

pub(super) fn resolve(base: &[u8], location: &[u8]) -> Result<Vec<u8>, Error> {
    let mut out = Vec::new();
    if scheme_end(location)
        .is_some_and(|end| end > 0 && !location[..end].iter().any(|b| b"/?#".contains(b)))
    {
        extend(&mut out, location)?;
        return Ok(out);
    }
    let url = parse(base).ok_or(Error::Invalid)?;
    extend(&mut out, url.scheme)?;
    extend(&mut out, b":")?;
    if !location.starts_with(b"//") {
        extend(&mut out, b"//")?;
        extend(&mut out, url.host)?;
        if let Some(mut port) = url.port {
            let mut digits = [0; 5];
            let mut i = digits.len();
            while port != 0 {
                i -= 1;
                digits[i] = (port % 10) as u8 + b'0';
                port /= 10;
            }
            extend(&mut out, b":")?;
            extend(&mut out, &digits[i..])?;
        }
        if !location.starts_with(b"/") {
            let parent = url
                .path
                .iter()
                .rposition(|&c| c == b'/')
                .map_or(&b"/"[..], |i| &url.path[..=i]);
            extend(&mut out, parent)?;
        }
    }
    extend(&mut out, location)?;
    Ok(out)
}

// OpdsImplicitAuth::hostOf deliberately uses a different split than begin().
pub(super) fn cookie_host(url: &[u8]) -> &[u8] {
    let start = scheme_end(url).map_or(0, |i| i + 3);
    url[start..]
        .split(|&b| matches!(b, b':' | b'/'))
        .next()
        .unwrap_or_default()
}

pub(super) fn authorize(start: &[u8]) -> Result<Vec<u8>, Error> {
    let mut url = Vec::new();
    extend(&mut url, start)?;
    for param in [
        &b"response_type=token"[..],
        b"client_id=http%3A%2F%2Fopds-spec.org%2Fauth%2Fclient",
        b"redirect_uri=opds%3A%2F%2Fauthorize%2F",
    ] {
        let key = param.split_inclusive(|&b| b == b'=').next().unwrap();
        if !url
            .split(|&c| matches!(c, b'?' | b'&'))
            .any(|s| s.starts_with(key))
        {
            let sep = if url.contains(&b'?') { b'&' } else { b'?' };
            extend(&mut url, &[sep])?;
            extend(&mut url, param)?;
        }
    }
    Ok(url)
}

pub(super) fn token(location: &[u8]) -> Result<Vec<u8>, Error> {
    const KEY: &[u8] = b"access_token=";
    let start = location
        .windows(KEY.len())
        .enumerate()
        .find_map(|(i, w)| {
            (w == KEY && (i == 0 || b"?#&".contains(&location[i - 1]))).then_some(i + KEY.len())
        })
        .ok_or(Error::Invalid)?;
    let mut bytes = location[start..]
        .split(|&c| c == b'&')
        .next()
        .unwrap_or_default();
    if bytes.is_empty() {
        return Err(Error::Invalid);
    }
    let mut out = Vec::new();
    out.try_reserve_exact(bytes.len())?;
    while let Some((&b, rest)) = bytes.split_first() {
        if let [b'%', hi, lo, tail @ ..] = bytes {
            if let (Some(a), Some(b)) = ((*hi as char).to_digit(16), (*lo as char).to_digit(16)) {
                out.push((a * 16 + b) as u8);
                bytes = tail;
                continue;
            }
        }
        out.push(b);
        bytes = rest;
    }
    Ok(out)
}
