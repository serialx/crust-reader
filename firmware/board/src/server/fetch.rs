//! Browser-initiated downloads. The shared job owns the temporary file
//! and commits only after this transport confirms the whole response.
use crate::http::{Buffer, Connect, Error, Request, Response, Result, Sink, Url};
use core::fmt::Write;

pub trait Target {
    fn cancelled(&self) -> bool;
    fn write(&mut self, bytes: &[u8]) -> bool;
    fn rewind(&mut self) -> bool;
}

#[derive(Default)]
pub struct Download {
    pub status: i32,
    pub total: usize,
    pub complete: bool,
    pub error: Buffer,
}

fn interval(value: &[u8]) -> Option<(usize, usize, usize)> {
    let value = core::str::from_utf8(value)
        .ok()?
        .trim_end_matches([' ', '\t']);
    let (start, tail) = value.strip_prefix("bytes ")?.split_once('-')?;
    let (end, size) = tail.split_once('/')?;
    let number = |s: &str| {
        if !s.as_bytes().iter().all(u8::is_ascii_digit) {
            return None;
        }
        s.parse::<usize>().ok()
    };
    let (start, end, size) = (number(start)?, number(end)?, number(size)?);
    (start <= end && end < size).then(|| (start, end + 1, size))
}

fn redirect(base: Url<'_>, location: &[u8]) -> Result<Buffer> {
    let to = core::str::from_utf8(location).map_err(|_| Error::Invalid)?;
    if to.is_empty() {
        return Err(Error::Invalid);
    }
    let mut next = Buffer::default();
    if Url::parse(location).is_err() {
        next.append(if base.tls { b"https:" } else { b"http:" })?;
        if !to.starts_with("//") {
            next.append(b"//")?;
            next.append(base.host.as_bytes())?;
            if base.port != if base.tls { 443 } else { 80 } {
                write!(next, ":{}", base.port).map_err(|_| Error::Memory)?;
            }
            if !to.starts_with('/') {
                let path = base.path.split('?').next().unwrap_or("");
                let parent = path.rsplit_once('/').map_or("", |(p, _)| p);
                next.append(parent.as_bytes())?;
                next.append(b"/")?;
            }
        }
    }
    next.append(location)?;
    Url::parse(next.bytes())?;
    Ok(next)
}

struct Transfer<'a, T> {
    target: &'a mut T,
    download: Download,
    resume: bool,
    held: usize,
    start: usize,
    end: Option<usize>,
}

impl<T: Target> Transfer<'_, T> {
    fn begin(&mut self, response: &Response) -> Result<()> {
        let facts = response.facts;
        if self.resume && facts.status == 206 {
            let (start, end, total) = response
                .field(b"content-range")
                .and_then(interval)
                .ok_or(Error::Invalid)?;
            if start != self.held
                || (self.download.total != 0 && total != self.download.total)
                || (facts.known_length && facts.length != end - start)
            {
                return Err(Error::Invalid);
            }
            self.end = Some(end);
            self.download.total = total;
        } else {
            if self.resume && self.held > 0 {
                if facts.status != 200 || !self.target.rewind() {
                    return Err(Error::Storage);
                }
                self.held = 0;
                self.start = 0;
            }
            self.download.total = if facts.known_length { facts.length } else { 0 };
            self.end = Some(self.download.total);
        }
        Ok(())
    }
}

impl<T: Target> Sink for Transfer<'_, T> {
    fn aborted(&mut self) -> bool {
        self.target.cancelled()
    }
    fn chunk(&mut self, data: &[u8], response: &Response) -> Result<()> {
        if !(200..300).contains(&response.facts.status) {
            if !self.resume {
                let room = 512 - self.download.error.bytes().len();
                self.download.error.append(&data[..data.len().min(room)])?;
                if data.len() >= room {
                    return Err(Error::Aborted);
                }
            }
            return Ok(());
        }
        if self.end.is_none() {
            self.begin(response)?;
        }
        let held = self.held.checked_add(data.len()).ok_or(Error::Invalid)?;
        if self.resume && self.end.is_some_and(|end| end != 0 && held > end) {
            return Err(Error::Invalid);
        }
        if !self.target.write(data) {
            return Err(Error::Storage);
        }
        self.held = held;
        Ok(())
    }
}

/// Follow up to five redirects. Only repeat a bodyless GET, and keep
/// caller headers on the original scheme, host and port.
pub fn download(
    io: &mut impl Connect,
    request: &Request,
    target: &mut impl Target,
    offset: usize,
    method: &str,
    body: &[u8],
    resume: bool,
) -> Result<Download> {
    let origin = Url::parse(request.url.bytes())?;
    let mut transfer = Transfer {
        target,
        download: Download::default(),
        resume,
        held: offset,
        start: offset,
        end: None,
    };
    let mut next = Request {
        timeout: request.timeout,
        ..Default::default()
    };
    next.url.set(request.url.bytes())?;
    next.agent.set(request.agent.bytes())?;
    let (mut attempts, mut redirects, mut stalled) = (0, 0, 0);
    while attempts < 20 && stalled < 3 {
        let url = Url::parse(next.url.bytes())?;
        let local = origin.tls == url.tls
            && origin.port == url.port
            && origin.host.eq_ignore_ascii_case(url.host);
        next.headers
            .set(if local { request.headers.bytes() } else { &[] })?;
        transfer.start = transfer.held;
        transfer.end = None;
        if resume && transfer.start > 0 {
            write!(next.headers, "Range: bytes={}-\r\n", transfer.start)
                .map_err(|_| Error::Memory)?;
        }
        let mut response = Response::default();
        let result = next.send(io, method, body, &mut transfer, &mut response);
        let status = response.facts.status;
        transfer.download.status = if status == 0 { -1 } else { status };
        if matches!(result, Err(Error::Memory)) {
            return Err(Error::Memory);
        }
        if matches!(
            result,
            Err(Error::Aborted | Error::Storage | Error::Invalid)
        ) {
            break;
        }
        if resume && matches!(status, 301 | 302 | 303 | 307 | 308) && redirects < 5 {
            let Some(to) = response.field(b"location") else {
                break;
            };
            next.url = redirect(url, to)?;
            redirects += 1;
            continue;
        }
        if !(200..300).contains(&status) {
            break;
        }
        if transfer.end.is_none() && transfer.begin(&response).is_err() {
            break;
        }
        if result.is_ok() {
            if resume
                && transfer
                    .end
                    .is_some_and(|end| end != 0 && transfer.held != end)
            {
                break;
            }
            if !resume || status != 206 || transfer.held == transfer.download.total {
                transfer.download.complete = true;
                break;
            }
        }
        if !resume {
            break;
        }
        attempts += 1;
        stalled = if transfer.held > transfer.start {
            0
        } else {
            stalled + 1
        };
    }
    Ok(transfer.download)
}
