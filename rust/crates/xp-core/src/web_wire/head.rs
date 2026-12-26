#![forbid(unsafe_code)]
//! Bounded HTTP/1 request head. Only the owned fields below cross into body
//! parsing. No request or transport borrow survives dispatch.
use super::*;

struct Head {
    request: Request,
    query: Vec<u8>,
    boundary: Option<Vec<u8>>,
    form: bool,
}

fn escapes(bytes: &[u8]) -> Result<()> {
    for (i, b) in bytes.iter().enumerate() {
        if *b == b'%'
            && !bytes
                .get(i + 1..i + 3)
                .is_some_and(|s| s.iter().all(u8::is_ascii_hexdigit))
        {
            return Err(Error::Invalid);
        }
    }
    Ok(())
}

fn content_length(bytes: &[u8]) -> Result<i32> {
    if bytes.is_empty() || !bytes.iter().all(u8::is_ascii_digit) {
        return Err(Error::Invalid);
    }
    bytes.iter().try_fold(0i32, |n, &b| {
        n.checked_mul(10)
            .and_then(|v| v.checked_add((b - b'0') as i32))
            .ok_or(Error::Limit)
    })
}

fn boundary(value: &[u8]) -> Result<Vec<u8>> {
    for attr in value.split(|&b| b == b';').skip(1) {
        if let Some((key, b)) = split(attr.trim_ascii(), b'=') {
            if key.eq_ignore_ascii_case(b"boundary") {
                let b = b
                    .strip_prefix(b"\"")
                    .map_or(Ok(b), |s| s.strip_suffix(b"\"").ok_or(Error::Invalid))?;
                if b.is_empty()
                    || b.len() > 70
                    || b.iter().any(|c| !c.is_ascii_graphic() || *c == b'"')
                {
                    return Err(Error::Invalid);
                }
                return copy(b);
            }
        }
    }
    Err(Error::Invalid)
}

#[inline(never)]
fn read_head(reader: &mut Reader<'_, impl Input>) -> Result<Head> {
    let mut line = Vec::new();
    reader.input.wait_for(Wait::Stream);
    reader.line(&mut line, false)?;
    // Parse each line separately. Even 64 long uncollected headers cost
    // one reusable line and one httparse slot.
    append(&mut line, b"\r\n\r\n", LINE + 4)?;
    let mut request = httparse::Request::new(&mut []);
    if !request
        .parse(&line)
        .map_err(|_| Error::Invalid)?
        .is_complete()
    {
        return Err(Error::Invalid);
    }
    let method = request.method.ok_or(Error::Invalid)?.as_bytes();
    let target = request.path.ok_or(Error::Invalid)?.as_bytes();
    let minor = request.version.ok_or(Error::Invalid)?;
    if !target.starts_with(b"/") && !(target == b"*" && method == b"OPTIONS")
        || target.iter().any(|b| b.is_ascii_control() || *b == b'#')
    {
        return Err(Error::Invalid);
    }
    escapes(target)?;
    let (path, query) = split(target, b'?').unwrap_or((target, b""));
    let accepts_body = matches!(method, b"POST" | b"PUT" | b"DELETE" | b"PATCH");
    let mut req = Request {
        method: copy(method)?,
        path: copy(path)?,
        minor,
        route: route(method, path)?,
        length: 0,
        host: Vec::new(),
        headers: Default::default(),
        args: Vec::new(),
    };
    let query = copy(query)?;
    let (mut length, mut marker, mut form) = (None, None, false);
    let (mut seen_host, mut seen_type) = (false, false);
    reader.input.wait_for(Wait::Stream);
    // Count even discarded headers, so many short fields cannot starve the loop.
    for _ in 0..=64 {
        reader.line(&mut line, false)?;
        if line.is_empty() {
            if accepts_body {
                req.length = length.unwrap_or(0)
            }
            return Ok(Head {
                request: req,
                query,
                boundary: marker,
                form,
            });
        }
        append(&mut line, b"\r\n\r\n", LINE + 4)?;
        let mut fields = [httparse::EMPTY_HEADER];
        let httparse::Status::Complete((_, [header])) =
            httparse::parse_headers(&line, &mut fields).map_err(|_| Error::Invalid)?
        else {
            return Err(Error::Invalid);
        };
        let key = header.name.as_bytes();
        let value = header.value.trim_ascii();
        if key.eq_ignore_ascii_case(b"Transfer-Encoding") {
            return Err(Error::LengthRequired);
        }
        if key.eq_ignore_ascii_case(b"Content-Length") {
            if length.is_some() {
                return Err(Error::Invalid);
            }
            length = Some(content_length(value)?);
        } else if key.eq_ignore_ascii_case(b"Host") {
            if seen_host {
                return Err(Error::Invalid);
            }
            seen_host = true;
            req.host = copy(value)?;
        } else if accepts_body && key.eq_ignore_ascii_case(b"Content-Type") {
            if seen_type {
                return Err(Error::Invalid);
            }
            seen_type = true;
            let mime = split(value, b';').map_or(value, |(mime, _)| mime.trim_ascii());
            if mime.eq_ignore_ascii_case(b"multipart/form-data") {
                marker = Some(boundary(value)?)
            }
            form = mime.eq_ignore_ascii_case(b"application/x-www-form-urlencoded");
        } else if let Some(i) = HEADERS.iter().position(|k| key.eq_ignore_ascii_case(k)) {
            req.headers[i] = copy(value)?;
        }
        if req.host.len() + req.headers.iter().map(Vec::len).sum::<usize>() > LINE {
            return Err(Error::Limit);
        }
    }
    Err(Error::Limit)
}

#[inline(never)]
pub fn parse(input: &mut impl Input, handler: &mut impl Handler) -> Result<Request> {
    let mut reader = Reader {
        input,
        remaining: None,
    };
    let Head {
        request: mut req,
        query,
        boundary,
        form,
    } = read_head(&mut reader)?;
    let n = req.length as usize;
    reader.input.begin_body(n);
    if let Some(marker) = boundary {
        req.arguments(
            &query,
            req.route == Route::Application(Application::UploadPost),
        )?;
        drop(query);
        reader.remaining = Some(n);
        multipart::parse(&mut reader, &mut req, &marker, handler)?;
        if reader.remaining != Some(0) {
            return Err(Error::Invalid);
        }
    } else if req.route == Route::Dav(Dav::Put) {
        raw(reader.input, &req, handler)?;
    } else {
        let limit = if form { FORM } else { PLAIN };
        if n > limit || (n > FORM && reader.input.available() > n + BLOCK) {
            return Err(Error::Limit);
        }
        req.arguments(&query, false)?;
        drop(query);
        if n > 0 {
            reader.input.wait_for(Wait::Post);
            let mut body = buffer(n)?;
            if read(reader.input, &mut body) != n {
                return Err(Error::Timeout);
            }
            if body.contains(&0) {
                return Err(Error::Invalid);
            }
            if form {
                escapes(&body)?;
                req.arguments(&body, false)?;
            } else {
                req.args.try_reserve(1).map_err(|_| Error::Limit)?;
                req.args.push((copy(b"plain")?, body));
            }
        }
    }
    Ok(req)
}
