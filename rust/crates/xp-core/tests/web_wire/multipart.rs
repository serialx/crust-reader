#![forbid(unsafe_code)]
use super::*;

fn disposition(line: &[u8], strict: bool) -> Result<(&[u8], Option<&[u8]>)> {
    if !strict {
        if !line
            .get(..19)
            .is_some_and(|s| s.eq_ignore_ascii_case(b"Content-Disposition"))
        {
            return Err(Error::Invalid);
        }
        let (_, tail) = split(line, b'=').ok_or(Error::Invalid)?;
        let name = tail.get(1..).ok_or(Error::Invalid)?;
        let strip_last = |s: &[u8]| s.len().saturating_sub(1);
        return Ok(if let Some((_, value)) = split(name, b'=') {
            (
                split(name, b'"').map_or(name, |(n, _)| n),
                Some(value.get(1..strip_last(value)).unwrap_or_default()),
            )
        } else {
            (&name[..strip_last(name)], None)
        });
    }
    let (header, mut rest) = split(line, b':').ok_or(Error::Invalid)?;
    if !header.eq_ignore_ascii_case(b"Content-Disposition") {
        return Err(Error::Invalid);
    }
    rest = space(rest);
    if !rest
        .get(..9)
        .is_some_and(|s| s.eq_ignore_ascii_case(b"form-data"))
    {
        return Err(Error::Invalid);
    }
    rest = space(&rest[9..]);
    let (mut name, mut file) = (None, None);
    while !rest.is_empty() {
        let attr = space(rest.strip_prefix(b";").ok_or(Error::Invalid)?);
        let (key, value) = split(attr, b'=').ok_or(Error::Invalid)?;
        let (value, tail) =
            split(value.strip_prefix(b"\"").ok_or(Error::Invalid)?, b'"').ok_or(Error::Invalid)?;
        if name.is_none() && key.eq_ignore_ascii_case(b"name") {
            name = Some(value)
        } else if file.is_none() && key.eq_ignore_ascii_case(b"filename") {
            file = Some(value)
        } else {
            return Err(Error::Invalid);
        }
        rest = space(tail);
    }
    Ok((name.ok_or(Error::Invalid)?, file))
}
fn space(mut s: &[u8]) -> &[u8] {
    while matches!(s.first(), Some(b' ' | b'\t')) {
        s = &s[1..]
    }
    s
}

#[inline(never)]
pub(super) fn parse(
    reader: &mut Reader<'_, impl Input>,
    req: &mut Request,
    boundary: &[u8],
    strict: bool,
    handler: &mut impl Handler,
) -> Result<()> {
    let fields = req.route != Route::Application(Application::UploadPost);
    let mut marker = copy(b"\r\n--")?;
    append(&mut marker, boundary, 74)?;
    let mut line = Vec::new();
    for _ in 0..3 {
        reader.line(&mut line, strict, false)?;
        if !line.is_empty() {
            break;
        }
    }
    if line != marker[2..] {
        return Err(Error::Invalid);
    }
    let mut field_count = 0;
    let mut field_bytes = 0;
    loop {
        reader.line(&mut line, strict, false)?;
        let (name, file) = disposition(&line, strict)?;
        let mut header = Vec::new();
        let mut mime = None;
        loop {
            reader.line(&mut header, strict, false)?;
            if header.is_empty() {
                break;
            }
            if strict
                && header
                    .get(..20)
                    .is_some_and(|s| s.eq_ignore_ascii_case(b"Content-Disposition:"))
            {
                return Err(Error::Invalid);
            }
            if header
                .get(..12)
                .is_some_and(|s| s.eq_ignore_ascii_case(b"Content-Type"))
            {
                mime = Some(copy(
                    split(&header, b':')
                        .and_then(|(_, s)| s.get(1..))
                        .unwrap_or_default(),
                )?);
            }
        }
        if let Some(mut filename) = file {
            if filename == b"blob" {
                filename = req.arg(b"filename").unwrap_or(filename);
                if strict && filename.is_empty() {
                    return Err(Error::Invalid);
                }
            }
            let part = Part {
                name,
                filename,
                mime: mime.as_deref().unwrap_or(b"text/plain"),
            };
            if stream(reader, req, &part, &marker, strict, handler)? {
                break;
            }
        } else {
            let mut value = Vec::new();
            let last = loop {
                let read = reader.line(&mut header, strict, true);
                let suffix = header.strip_prefix(&marker[2..]);
                let last = suffix == Some(b"--".as_slice());
                if !(last && read == Err(Error::Timeout) && reader.remaining == Some(0)) {
                    read?
                }
                if last || suffix == Some(b"") || (!strict && suffix.is_some()) {
                    break last;
                }
                if !strict && header.is_empty() && reader.input.batch().is_empty() {
                    return Err(Error::Timeout);
                }
                if !value.is_empty() {
                    append(&mut value, b"\n", LINE)?
                }
                append(&mut value, &header, LINE)?;
            };
            field_count += 1;
            // Only the stock parser prepends text fields to the query.
            if fields {
                field_bytes += name.len() + value.len();
                if field_bytes > LINE {
                    return Err(Error::Limit);
                }
                // WebServer::arg checks _postArgs first, even during later file callbacks.
                req.args.try_reserve(1).map_err(|_| Error::Limit)?;
                req.args.insert(field_count - 1, (copy(name)?, value));
            }
            if last {
                break;
            }
            if field_count >= 32 {
                return Err(Error::Invalid);
            }
        }
    }
    if fields {
        req.args.truncate(32);
    }
    Ok(())
}

#[inline(never)]
fn stream(
    reader: &mut Reader<'_, impl Input>,
    req: &Request,
    part: &Part<'_>,
    marker: &[u8],
    strict: bool,
    handler: &mut impl Handler,
) -> Result<bool> {
    let deliver = req.method == b"POST"
        && matches!(
            req.path.as_slice(),
            b"/upload" | b"/api/plugin-fs" | b"/api/fonts/upload"
        );
    let mut emit = |stage, total, bytes: &[u8]| {
        if deliver {
            handler.data(req, Some(part), stage, total, bytes)
        }
    };
    reader.input.wait_for(Wait::Upload);
    let mut buf = buffer(BLOCK)?;
    emit(Stage::Start, 0, &[]);
    let (mut matched, mut total, mut used) = (0, 0, 0);
    // Hold only a possible boundary prefix. A failed match can restart at CR.
    loop {
        let Some(b) = reader.byte() else {
            emit(Stage::Abort, total, &buf[..used]);
            return Err(Error::Timeout);
        };
        if b == marker[matched] {
            matched += 1;
            if matched == marker.len() {
                break;
            }
            continue;
        }
        for c in marker[..matched]
            .iter()
            .copied()
            .chain((b != b'\r').then_some(b))
        {
            if used == BLOCK {
                emit(Stage::Write, total, &buf);
                total += used;
                used = 0
            }
            buf[used] = c;
            used += 1;
        }
        matched = usize::from(b == b'\r');
    }
    let mut last = false;
    if strict {
        let first = reader.byte();
        last = first == Some(b'-');
        let valid = if last {
            reader.byte() == Some(b'-')
                && (reader.remaining == Some(0)
                    || (reader.byte() == Some(b'\r') && reader.byte() == Some(b'\n')))
        } else {
            first == Some(b'\r') && reader.byte() == Some(b'\n')
        };
        if !valid || (last && reader.input.checked() && reader.remaining != Some(0)) {
            emit(Stage::Abort, total, &buf[..used]);
            return Err(Error::Invalid);
        }
    }
    emit(Stage::Write, total, &buf[..used]);
    total += used;
    emit(Stage::End, total, &buf[..used]);
    if !reader.input.connected() {
        emit(Stage::Abort, total, &buf[..used]);
        return Err(Error::Timeout);
    }
    if !strict {
        let mut suffix = Vec::new();
        reader.line(&mut suffix, false, false)?;
        last = suffix == b"--";
    }
    Ok(last)
}
