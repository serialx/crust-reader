//! Blocking transport for a single loop task. No borrowed span survives its callback.
//! The historical W1 pump below pins Arduino behavior. The session uses
//! head::parse and consumes only the declared body.
extern crate alloc;
use alloc::vec::Vec;

mod head;
mod multipart;
pub mod response;
pub mod session;
pub mod websocket;

pub const WAIT_MS: u32 = 5000;
const LINE: usize = 8192;
// Provisional limits for the host experiment. Plain JSON must accommodate a
// 64 KiB encoded field plus its envelope (web/rpc.rs). Form decoding also
// holds the decoded values until the transport can release the input.
const PLAIN: usize = 72 * 1024;
const FORM: usize = 32 * 1024;
const BLOCK: usize = 1436;
pub const HEADERS: [&[u8]; 8] = [
    b"Authorization",
    b"If-None-Match",
    b"Depth",
    b"Destination",
    b"Overwrite",
    b"If",
    b"Lock-Token",
    b"Timeout",
];

#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub enum Error {
    Limit,
    Invalid,
    Timeout,
    BadUpload,
    Stalled,
}
pub type Result<T> = core::result::Result<T, Error>;
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Wait {
    Upload,
    Stream,
    Raw,
    Post,
    Frame,
}

pub trait Input {
    // Only the legacy W1 oracle permits incomplete or unmasked frames.
    fn checked(&self) -> bool {
        false
    }
    fn begin_body(&mut self, _n: usize) {}
    fn available(&self) -> usize {
        0
    }
    fn wait_for(&mut self, _kind: Wait) {}
    fn now(&self, fallback: u32) -> u32 {
        fallback
    }
    fn read_into(&mut self, out: &mut [u8]) -> usize {
        let batch = self.batch();
        let n = batch.len().min(out.len());
        out[..n].copy_from_slice(&batch[..n]);
        self.consume(n);
        n
    }
    /// Wait for a nonempty batch, returning empty on disconnect or timeout.
    fn batch(&mut self) -> &[u8];
    fn consume(&mut self, n: usize);
    fn connected(&self) -> bool;
}
pub trait Output {
    fn flush(&mut self) -> Result<()> {
        Ok(())
    }

    /// A short write must close the socket and return Stalled.
    fn write(&mut self, bytes: &[u8]) -> Result<()>;
}
fn append(out: &mut Vec<u8>, bytes: &[u8], limit: usize) -> Result<()> {
    if bytes.len() > limit.saturating_sub(out.len()) {
        return Err(Error::Limit);
    }
    let end = out.len() + bytes.len();
    if end > out.capacity() {
        let target = end.next_multiple_of(64).min(limit);
        out.try_reserve_exact(target - out.len())
            .map_err(|_| Error::Limit)?;
    }
    out.extend_from_slice(bytes);
    Ok(())
}
fn copy(bytes: &[u8]) -> Result<Vec<u8>> {
    let mut buf = Vec::new();
    append(&mut buf, bytes, bytes.len())?;
    Ok(buf)
}
fn buffer(n: usize) -> Result<Vec<u8>> {
    let mut bytes = Vec::new();
    bytes.try_reserve_exact(n).map_err(|_| Error::Limit)?;
    bytes.resize(n, 0);
    Ok(bytes)
}
fn read(input: &mut impl Input, out: &mut [u8]) -> usize {
    let mut done = 0;
    while done < out.len() {
        let n = input.read_into(&mut out[done..]);
        if n == 0 {
            break;
        }
        done += n;
    }
    done
}
fn number(mut s: &[u8]) -> i32 {
    s = s.trim_ascii_start();
    let neg = s.starts_with(b"-");
    if neg || s.starts_with(b"+") {
        s = &s[1..]
    }
    let mut n = 0i32;
    for &c in s {
        if !c.is_ascii_digit() {
            break;
        }
        n = n.saturating_mul(10).saturating_sub((c - b'0') as i32);
    }
    if neg {
        n
    } else {
        n.saturating_neg()
    }
}
fn split(s: &[u8], c: u8) -> Option<(&[u8], &[u8])> {
    let i = s.iter().position(|&b| b == c)?;
    Some((&s[..i], &s[i + 1..]))
}
fn decode(s: &[u8]) -> Result<Vec<u8>> {
    let mut out = copy(s)?;
    let mut pos = 0;
    let mut i = 0;
    while i < s.len() {
        let mut c = s[i];
        i += 1;
        if c == b'%' && i + 2 <= s.len() {
            c = 0;
            for &h in &s[i..i + 2] {
                let Some(n) = (h as char).to_digit(16) else {
                    break;
                };
                c = c * 16 + n as u8;
            }
            i += 2;
        } else if c == b'+' {
            c = b' '
        }
        out[pos] = c;
        pos += 1;
    }
    out.truncate(pos);
    Ok(out)
}

#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub enum Application {
    Root,
    FileList,
    Jszip,
    PageEpubOptimizer,
    PagePluginHost,
    PageCss,
    PageIcons,
    PageIcon,
    Status,
    FileListData,
    Download,
    UploadPost,
    CreateFolder,
    Rename,
    Move,
    Delete,
    SettingsPage,
    GetSettings,
    PostSettings,
    FontsPage,
    FontList,
    FontUpload,
    FontDelete,
    GetOpdsServers,
    PostOpdsServer,
    DeleteOpdsServer,
    PluginList,
    PluginFile,
    PagePlugins,
    PluginRunnerPage,
    PluginJobSubmit,
    PluginJobClaim,
    PluginJobComplete,
    PluginJobStatus,
    Relay,
    Crypto,
    Fetch,
    BookKey,
    PluginFs,
    GetWifiNetworks,
    PostWifiNetwork,
    DeleteWifiNetwork,
}
#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub enum Route {
    Application(Application),
    Dav(Dav),
    Fallback,
}
// Discriminants match WebDAVHandler::methodId and xp_dav_handle.
#[derive(Debug, PartialEq, Eq, Clone, Copy)]
#[repr(u8)]
pub enum Dav {
    Options,
    Propfind,
    Get,
    Head,
    Put,
    Delete,
    Mkcol,
    Move,
    Copy,
    Lock,
    Unlock,
}
const DAV: &[(&[u8], Dav)] = &[
    (b"OPTIONS", Dav::Options),
    (b"PROPFIND", Dav::Propfind),
    (b"GET", Dav::Get),
    (b"HEAD", Dav::Head),
    (b"PUT", Dav::Put),
    (b"DELETE", Dav::Delete),
    (b"MKCOL", Dav::Mkcol),
    (b"MOVE", Dav::Move),
    (b"COPY", Dav::Copy),
    (b"LOCK", Dav::Lock),
    (b"UNLOCK", Dav::Unlock),
];
const APPLICATION: &[(&[u8], &[u8], Application)] = &[
    (b"GET", b"/", Application::Root),
    (b"GET", b"/files", Application::FileList),
    (b"GET", b"/js/jszip.min.js", Application::Jszip),
    (
        b"GET",
        b"/js/epub-optimizer.js",
        Application::PageEpubOptimizer,
    ),
    (b"GET", b"/js/plugin-host.js", Application::PagePluginHost),
    (b"GET", b"/assets/web.css", Application::PageCss),
    (b"GET", b"/assets/icons.svg", Application::PageIcons),
    (
        b"GET",
        b"/assets/crosspoint-icon.svg",
        Application::PageIcon,
    ),
    (b"GET", b"/api/status", Application::Status),
    (b"GET", b"/api/files", Application::FileListData),
    (b"GET", b"/download", Application::Download),
    (b"POST", b"/upload", Application::UploadPost),
    (b"POST", b"/mkdir", Application::CreateFolder),
    (b"POST", b"/rename", Application::Rename),
    (b"POST", b"/move", Application::Move),
    (b"POST", b"/delete", Application::Delete),
    (b"GET", b"/settings", Application::SettingsPage),
    (b"GET", b"/api/settings", Application::GetSettings),
    (b"POST", b"/api/settings", Application::PostSettings),
    (b"GET", b"/fonts", Application::FontsPage),
    (b"GET", b"/api/fonts", Application::FontList),
    (b"POST", b"/api/fonts/upload", Application::FontUpload),
    (b"POST", b"/api/fonts/delete", Application::FontDelete),
    (b"GET", b"/api/opds", Application::GetOpdsServers),
    (b"POST", b"/api/opds", Application::PostOpdsServer),
    (b"POST", b"/api/opds/delete", Application::DeleteOpdsServer),
    (b"GET", b"/api/plugins", Application::PluginList),
    (b"GET", b"/plugin", Application::PluginFile),
    (b"GET", b"/plugins", Application::PagePlugins),
    (b"GET", b"/plugins-run", Application::PluginRunnerPage),
    (b"POST", b"/api/plugin-jobs", Application::PluginJobSubmit),
    (
        b"GET",
        b"/api/plugin-jobs/claim",
        Application::PluginJobClaim,
    ),
    (
        b"POST",
        b"/api/plugin-jobs/complete",
        Application::PluginJobComplete,
    ),
    (
        b"GET",
        b"/api/plugin-jobs/status",
        Application::PluginJobStatus,
    ),
    (b"POST", b"/api/relay", Application::Relay),
    (b"POST", b"/api/crypto", Application::Crypto),
    (b"POST", b"/api/fetch", Application::Fetch),
    (b"POST", b"/api/book-key", Application::BookKey),
    (b"POST", b"/api/plugin-fs", Application::PluginFs),
    (b"GET", b"/api/wifi", Application::GetWifiNetworks),
    (b"POST", b"/api/wifi", Application::PostWifiNetwork),
    (b"POST", b"/api/wifi/delete", Application::DeleteWifiNetwork),
];
const OTHER: &[&[u8]] = &[
    b"POST",
    b"CONNECT",
    b"TRACE",
    b"PROPPATCH",
    b"SEARCH",
    b"BIND",
    b"REBIND",
    b"UNBIND",
    b"ACL",
    b"REPORT",
    b"MKACTIVITY",
    b"CHECKOUT",
    b"MERGE",
    b"MSEARCH",
    b"NOTIFY",
    b"SUBSCRIBE",
    b"UNSUBSCRIBE",
    b"PATCH",
    b"PURGE",
    b"MKCALENDAR",
    b"LINK",
    b"UNLINK",
];
fn route(method: &[u8], path: &[u8]) -> Result<Route> {
    for &(verb, uri, app) in APPLICATION {
        if method == verb && path == uri {
            return Ok(Route::Application(app));
        }
    }
    if let Some(&(_, verb)) = DAV.iter().find(|(m, _)| *m == method) {
        return Ok(Route::Dav(verb));
    }
    if OTHER.contains(&method) {
        return Ok(Route::Fallback);
    }
    Err(Error::Invalid)
}

pub type Arguments = Vec<(Vec<u8>, Vec<u8>)>;
pub struct Request {
    pub method: Vec<u8>,
    pub path: Vec<u8>,
    pub minor: u8,
    pub route: Route,
    pub length: i32,
    pub host: Vec<u8>,
    pub headers: [Vec<u8>; 8],
    pub args: Arguments,
}
impl Request {
    /// The caller supplies AP mode. The Host check uses the same C-string
    /// and port boundary as UrlUtils::isForeignHost.
    pub fn redirect(&self, ap: bool) -> bool {
        if !ap || !matches!(self.method.as_slice(), b"GET" | b"HEAD") {
            return false;
        }
        let host = self
            .host
            .split(|c| matches!(c, 0 | b':'))
            .next()
            .unwrap_or_default();
        !host.starts_with(b"[")
            && !host[host.len().saturating_sub(6)..].eq_ignore_ascii_case(b".local")
            && host.contains(&b'.')
            && host.iter().any(|c| *c != b'.' && !c.is_ascii_digit())
    }
    pub fn arg(&self, name: &[u8]) -> Option<&[u8]> {
        self.args
            .iter()
            .find(|(k, _)| k == name)
            .map(|(_, v)| v.as_slice())
    }
    fn arguments(&mut self, s: &[u8], strict: bool) -> Result<()> {
        for (index, pair) in s.split(|&c| c == b'&').enumerate() {
            if strict && index >= 32 {
                return Err(Error::BadUpload);
            }
            if let Some((k, v)) = split(pair, b'=') {
                if self.args.len() >= 64 {
                    return Err(Error::Limit);
                }
                self.args.try_reserve(1).map_err(|_| Error::Limit)?;
                self.args.push((decode(k)?, decode(v)?));
            }
        }
        Ok(())
    }
}
#[derive(Clone, Copy)]
pub enum Stage {
    Start,
    Write,
    End,
    Abort,
}
pub struct Part<'a> {
    pub name: &'a [u8],
    pub filename: &'a [u8],
    pub mime: &'a [u8],
}
pub trait Handler {
    fn data(
        &mut self,
        request: &Request,
        part: Option<&Part<'_>>,
        stage: Stage,
        total: usize,
        chunk: &[u8],
    );
    fn handle(&mut self, request: &Request);
}

struct Reader<'a, I> {
    input: &'a mut I,
    remaining: Option<usize>,
}
impl<I: Input> Reader<'_, I> {
    fn byte(&mut self) -> Option<u8> {
        if self.remaining == Some(0) {
            return None;
        }
        let c = *self.input.batch().first()?;
        self.input.consume(1);
        if let Some(n) = &mut self.remaining {
            *n -= 1
        }
        Some(c)
    }
    fn line(&mut self, out: &mut Vec<u8>, strict: bool, text: bool) -> Result<()> {
        out.clear();
        while let Some(b) = self.byte() {
            if b == b'\r' {
                if strict {
                    return if self.byte() == Some(b'\n') {
                        Ok(())
                    } else {
                        Err(Error::Invalid)
                    };
                }
                while let Some(c) = self.byte() {
                    if c == b'\n' {
                        break;
                    }
                }
                return Ok(());
            }
            if strict && (b == b'\n' || (!text && b == 0)) {
                return Err(Error::Invalid);
            }
            append(out, &[b], LINE)?;
        }
        if strict {
            Err(Error::Timeout)
        } else {
            Ok(())
        }
    }
}
#[inline(never)]
fn raw(input: &mut impl Input, req: &Request, handler: &mut impl Handler) -> Result<()> {
    input.wait_for(Wait::Raw);
    let mut buf = buffer(BLOCK)?;
    handler.data(req, None, Stage::Start, 0, &[]);
    let mut total = 0;
    let mut size = 0;
    while total < req.length as usize {
        let n = BLOCK.min(req.length as usize - total);
        size = read(input, &mut buf[..n]);
        if size == 0 {
            handler.data(req, None, Stage::Abort, total, &[]);
            return Err(Error::Timeout);
        }
        total += size;
        handler.data(req, None, Stage::Write, total, &buf[..size]);
        if input.checked() && size < n {
            handler.data(req, None, Stage::Abort, total, &[]);
            return Err(Error::Timeout);
        }
    }
    handler.data(req, None, Stage::End, total, &buf[..size]);
    Ok(())
}

/// One request per accepted socket. The owner drops the socket even on success.
/// The checked endpoint has its own literal 400 response on malformed metadata.
fn serve(input: &mut impl Input, handler: &mut impl Handler) -> Result<()> {
    let mut reader = Reader {
        input,
        remaining: None,
    };
    let mut line = Vec::new();
    let prefix = b"POST /upload";
    let mut strict = false;
    let mut terminated = false;
    while let Some(c) = reader.byte() {
        if c == b'\r' {
            terminated = true;
            if strict {
                if reader.byte() != Some(b'\n') {
                    return Err(Error::BadUpload);
                }
            } else {
                while let Some(b) = reader.byte() {
                    if b == b'\n' {
                        break;
                    }
                }
            }
            break;
        }
        if line == prefix && matches!(c, b' ' | b'?') {
            strict = true
        }
        if strict && matches!(c, 0 | b'\n') {
            return Err(Error::BadUpload);
        }
        append(&mut line, &[c], LINE).map_err(|e| if strict { Error::BadUpload } else { e })?;
    }
    if strict && !terminated {
        return Err(Error::BadUpload);
    }
    let (method, rest) = split(&line, b' ').ok_or(Error::Invalid)?;
    let (target, version) = split(rest, b' ').ok_or(Error::Invalid)?;
    let (path, query) = split(target, b'?').unwrap_or((target, b""));
    let selected = route(method, path)?;
    let mut req = Request {
        method: copy(method)?,
        path: copy(path)?,
        minor: number(version.get(7..).unwrap_or_default()) as u8,
        route: selected,
        length: 0,
        host: Vec::new(),
        headers: Default::default(),
        args: Vec::new(),
    };
    let accepts_body = matches!(method, b"POST" | b"PUT" | b"DELETE" | b"PATCH");
    let query = copy(query)?;
    let mut boundary = None;
    let mut encoded = false;
    loop {
        reader
            .line(&mut line, strict, false)
            .map_err(|e| if strict { Error::BadUpload } else { e })?;
        let Some((key, value)) = split(&line, b':') else {
            break;
        };
        // Non-body methods skip exactly one byte after the colon.
        let value = if accepts_body {
            value.trim_ascii()
        } else {
            value.get(1..).unwrap_or_default()
        };
        if key.eq_ignore_ascii_case(b"Host") {
            req.host = copy(value)?
        }
        if let Some(i) = HEADERS.iter().position(|k| key.eq_ignore_ascii_case(k)) {
            req.headers[i] = copy(value)?;
        }
        if req.host.len() + req.headers.iter().map(Vec::len).sum::<usize>() > LINE {
            return Err(Error::Limit);
        }
        if !accepts_body {
            continue;
        }
        if key.eq_ignore_ascii_case(b"Content-Length") {
            req.length = number(value)
        }
        if key.eq_ignore_ascii_case(b"Content-Type") {
            if value.starts_with(b"multipart/") {
                let mut b = copy(split(value, b'=').map_or(value, |(_, s)| s))?;
                if strict && b.is_empty() {
                    return Err(Error::BadUpload);
                }
                b.retain(|&c| c != b'"');
                if b.len() > 70 {
                    return Err(Error::Invalid);
                }
                boundary = Some(b)
            } else if value.starts_with(b"application/x-www-form-urlencoded") {
                encoded = true;
                boundary = None;
            } else if value.starts_with(b"text/plain") {
                boundary = None
            }
        }
    }
    drop(line);
    if let Some(boundary) = boundary {
        req.arguments(&query, strict)?;
        drop(query);
        if strict && req.length != 0 {
            reader.remaining = Some(req.length as usize)
        }
        multipart::parse(&mut reader, &mut req, &boundary, strict, handler).map_err(|e| {
            if strict {
                Error::BadUpload
            } else {
                e
            }
        })?;
    } else if req.route == Route::Dav(Dav::Put) {
        raw(reader.input, &req, handler)?;
    } else {
        // No request chunk decoder or 100 Continue in the linked WebServer.
        let mut body = Vec::new();
        let limit = if encoded { FORM } else { PLAIN };
        if req.length as usize > limit {
            return Err(Error::Limit);
        }
        // Leave one receive block of slack only on large requests. This keeps
        // the final available() read from doubling a large live allocation.
        let declared = req.length as usize;
        let reserved = if declared > FORM {
            (declared + BLOCK).min(limit)
        } else {
            declared
        };
        body.try_reserve_exact(reserved).map_err(|_| Error::Limit)?;
        while body.len() < req.length as usize {
            let bytes = reader.input.batch();
            let n = bytes.len();
            if n == 0 {
                return Err(Error::Timeout);
            }
            let ceiling = if declared > FORM { reserved } else { limit };
            append(&mut body, bytes, ceiling)?;
            reader.input.consume(n);
        }
        if let Some(n) = body.iter().position(|&c| c == 0) {
            body.truncate(n)
        }
        req.arguments(&query, false)?;
        drop(query);
        if encoded {
            req.arguments(&body, false)?;
        } else if req.length > 0 {
            req.args.try_reserve(1).map_err(|_| Error::Limit)?;
            req.args.push((copy(b"plain")?, body));
        }
    }
    handler.handle(&req);
    Ok(())
}

/// The accept loop holds one socket until data arrives or the initial wait
/// expires. All terminal results release it, including successful dispatch.
#[derive(Debug, PartialEq, Eq)]
pub enum Disposition {
    Wait,
    Close(Result<()>),
}

pub fn pump(
    input: &mut impl Input,
    handler: &mut impl Handler,
    elapsed: u32,
    ready: bool,
) -> Disposition {
    if !input.connected() {
        return Disposition::Close(Err(Error::Timeout));
    }
    if ready {
        return Disposition::Close(serve(input, handler));
    }
    if elapsed <= WAIT_MS {
        Disposition::Wait
    } else {
        Disposition::Close(Err(Error::Timeout))
    }
}
