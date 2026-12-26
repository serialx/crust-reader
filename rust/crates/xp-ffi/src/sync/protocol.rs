//! KOSync request and response policy. The SDK owns HTTP and the native strings.
use crate::json::Value as Json;
use xp_core::json::{
    number,
    parse_number::Number,
    reader::{Error, Kind, MAX_DEPTH},
    write_string,
};
use xp_core::sync::mapping::{Rich, Span};

#[path = "client.rs"]
mod client;
pub(crate) use client::{execute, login, Fields, Input, Output, Path};
use client::{view, Session};

pub(crate) trait Receive {
    fn receive(&mut self, value: &Output);
}
pub(crate) enum Request<'a> {
    Auth,
    Create,
    Get(&'a [u8], &'a mut dyn Receive),
    Put(&'a Input),
}

#[derive(Clone, Copy, PartialEq)]
enum Method {
    Auth,
    Create,
    Get,
    Put,
}

struct Body<'a, 'b>(&'a Session<'b>);
impl Body<'_, '_> {
    fn append(&self, part: &[u8]) -> Result<(), Error> {
        self.0.append(part);
        Ok(())
    }
    fn text(&self, prefix: &[u8], s: Span) -> Result<(), Error> {
        self.append(prefix)?;
        if s.len > xp_core::json::reader::MAX_RETAINED_STRING_BYTES {
            return self.append(b"null");
        }
        // SAFETY: input fields live through PUT and the credential temporary through this write.
        write_string(unsafe { view(s) }, |p| self.append(p))
    }
    fn float(&self, prefix: &[u8], n: f32) -> Result<(), Error> {
        self.append(prefix)?;
        self.append(number::float(n, &mut [0; 32]))
    }
    fn integer(&self, prefix: &[u8], n: u32) -> Result<(), Error> {
        self.append(prefix)?;
        self.append(number::integer(n.into(), &mut [0; 32]))
    }
}
fn write_request(
    request: &Request<'_>,
    t: &Session<'_>,
    user: Span,
    server: u8,
) -> Result<(), Error> {
    let body = Body(t);
    let Request::Put(input) = request else {
        body.text(br#"{"username":"#, user)?;
        body.text(br#","password":"#, t.secret(false))?;
        return body.append(b"}");
    };
    body.text(br#"{"document":"#, input.document)?;
    if input.has_metadata {
        let m = &input.metadata;
        body.text(br#","metadata":{"filename":"#, m.filename)?;
        body.text(br#","title":"#, m.title)?;
        body.text(br#","authors":"#, m.authors)?;
        let optional = [b"isbn".as_slice(), b"asin", b"series", b"series_index"];
        let mut present = [false; 4];
        if server == 2 {
            for ((key, value), used) in optional
                .iter()
                .zip([m.isbn, m.asin, m.series])
                .zip(&mut present)
            {
                if value.len != 0 {
                    *used = true;
                    body.append(b",")?;
                    write_string(key, |p| body.append(p))?;
                    body.text(b":", value)?;
                }
            }
            if m.has_index {
                present[3] = true;
                body.float(br#","series_index":"#, m.index)?;
            }
        }
        // SAFETY: the reader retains the metadata strings until the request completes.
        let raw = unsafe { view(m.extra) };
        let mut legacy = super::alloc::vec::Vec::new();
        let root = Json::parse(raw, MAX_DEPTH).or_else(|error| {
            // The metadata activity reads at most 2 KiB. Only the released sidecar
            // template needs a writable copy for its zero-padded integer IDs.
            if raw.len() > 2048
                || !raw
                    .windows(2)
                    .any(|p| p[0] == b'0' && p[1].is_ascii_digit())
            {
                return Err(error);
            }
            legacy
                .try_reserve_exact(raw.len())
                .map_err(|_| Error::Sink)?;
            legacy.extend_from_slice(raw);
            crate::plugin::sidecar::parse(&mut legacy)
        });
        if let Ok(root) = root {
            root.unique_members(|key, value| {
                if !matches!(value.kind, Kind::String | Kind::Bool(_) | Kind::Number) {
                    return Ok(());
                }
                let decoded = key.decoded()?;
                let name = decoded.split(|&b| b == 0).next().unwrap_or_default();
                if matches!(name, b"filename" | b"title" | b"authors")
                    || optional
                        .iter()
                        .zip(present)
                        .any(|(&k, used)| used && k == name)
                {
                    return Ok(());
                }
                // SyncJson's C-string lookup truncated dynamic keys at NUL.
                if name.len() != decoded.len() {
                    return Ok(());
                }
                body.append(b",")?;
                write_string(name, |p| body.append(p))?;
                body.append(b":")?;
                value.serialize(&mut |p| body.append(p))
            })?;
        }
        body.append(b"}")?;
    }

    body.text(br#","progress":"#, input.progress)?;
    body.float(br#","percentage":"#, input.percentage)?;
    body.append(br#","device":"CrossPoint","device_id":"crosspoint-reader""#)?;
    if input.has_position && server != 1 {
        let r = &input.rich;
        body.integer(br#","position":{"pctQ":"#, r.pct)?;
        body.integer(br#","spine":"#, r.spine.into())?;
        body.integer(br#","page":"#, r.page.into())?;
        body.integer(br#","pages":"#, r.pages.into())?;
        if r.has_paragraph != 0 {
            body.integer(br#","para":"#, r.paragraph.into())?;
        }
        if (1..=120).contains(&input.xpath.len) {
            body.text(br#","xpath":"#, input.xpath)?;
        }
        body.append(b"}")?;
    }
    body.append(b"}")
}

fn integral(value: Json<'_>, min: i64, max: i64) -> i64 {
    let float = |f: f64| {
        if f >= min as f64 && (f < max as f64 || (max != i64::MAX && f == max as f64)) {
            f as i64
        } else {
            0
        }
    };
    match value.coerced_number() {
        Some(Number::Signed(n)) if (min..=max).contains(&n) => n,
        Some(Number::Unsigned(n)) if n <= max as u64 => n as i64,
        Some(Number::Double(f)) => float(f),
        Some(Number::Float(f)) => float(f64::from(f)),
        _ => 0,
    }
}

// CREngine 20260812 numbers both unique EPUB body nodes. Remove the inner
// index first so both offsets refer to the original string.
fn normalize(text: &[u8]) -> Path {
    let outer = text.starts_with(b"/body[1]/DocFragment[");
    let start = if outer { 8 } else { 5 };
    let inner = if outer || text.starts_with(b"/body/DocFragment[") {
        text.get(start..)
            .and_then(|rest| rest.iter().position(|&b| b == b']'))
            .map(|i| start + i + 1)
            .filter(|&at| text.get(at..).is_some_and(|s| s.starts_with(b"/body[1]")))
            .map_or(0, |at| at + 5)
    } else {
        0
    };
    Path {
        text: Span::new(text),
        inner,
        outer,
    }
}
fn read_progress(
    document: &[u8],
    output: &mut dyn Receive,
    root: Json<'_>,
    t: &Session<'_>,
    server: u8,
) -> Result<(), Error> {
    // Decode fallible strings before the first model mutation.
    let text = |key: &[u8]| root.member(key).converted_text().map_err(|_| Error::Sink);
    let progress = text(b"progress")?;
    let device = text(b"device")?;
    let device_id = text(b"device_id")?;
    let pos = root.member(b"position");
    let has_pos = server != 1 && pos.kind == Kind::Object;
    let path = pos
        .member(b"xpath")
        .string_or_empty()
        .map_err(|_| Error::Sink)?;

    let field = |key: &[u8]| integral(pos.member(key), 0, u16::MAX.into()) as u16;
    let para = field(b"para");
    let value = Output {
        document: Span::new(document),
        progress: normalize(&progress),
        device: Span::new(&device),
        device_id: Span::new(&device_id),
        timestamp: integral(root.member(b"timestamp"), i64::MIN, i64::MAX),
        percentage: root
            .member(b"percentage")
            .coerced_number()
            .map_or(0.0, |n| n.percentage()),
        has_position: has_pos,
        rich: Rich {
            pct: integral(pos.member(b"pctQ"), 0, u32::MAX.into()) as u32,
            spine: field(b"spine"),
            page: field(b"page"),
            pages: field(b"pages").max(1),
            paragraph: para,
            has_paragraph: (para != 0).into(),
        },
        xpath: normalize(path.split(|&b| b == 0).next().unwrap_or_default()),
    };
    output.receive(&value);
    t.received(&value);
    Ok(())
}
fn status(method: Method, code: i32) -> u32 {
    if code <= 0 {
        return 2;
    }
    if method == Method::Get && code == 204 {
        return 6;
    }
    if (200..300).contains(&code) {
        return 0;
    }
    if method == Method::Create {
        return if code == 402 { 8 } else { 4 };
    }
    if code == 401 {
        return 3;
    }
    if method == Method::Get && code == 404 {
        return 6;
    }
    4
}

fn run(request: Request<'_>, t: &Session<'_>) -> u32 {
    let method = match &request {
        Request::Auth => Method::Auth,
        Request::Create => Method::Create,
        Request::Get(..) => Method::Get,
        Request::Put(_) => Method::Put,
    };
    t.status(0);
    let account = t.account();
    if account.user.len == 0 || !account.password {
        t.log(0, 0);
        return 1;
    }
    // SAFETY: the credential store lends its configured URL for the synchronous request.
    let (base, prefix) = xp_core::sync::credentials::base_url(unsafe { view(account.server) });
    if prefix {
        t.url(b"http://");
    }
    t.url(base);
    t.url(match method {
        Method::Auth => b"/users/auth",
        Method::Create => b"/users/create",
        Method::Get => b"/syncs/progress/",
        Method::Put => b"/syncs/progress",
    });
    if let Request::Get(document, _) = &request {
        t.url(document);
        t.url(b"?position_kinds=locator,percentage");
    }
    t.log(1 + method as u32, 0);
    if !t.ready() {
        t.log(5, 0);
        return 7;
    }
    let payload = matches!(method, Method::Create | Method::Put);
    if payload {
        if write_request(&request, t, account.user, account.server_type).is_err() {
            return 7;
        }
        if method == Method::Put {
            t.log(14, 0);
        }
    }
    if !t.begin() {
        t.log(6, 0);
        return 2;
    }
    t.custom();
    t.header(b"Accept", Span::new(b"application/vnd.koreader.v1+json"));
    if method != Method::Create {
        t.header(b"x-auth-user", account.user);
        t.header(b"x-auth-key", t.secret(false));
        t.header(b"Authorization", t.secret(true));
    }
    if payload {
        t.header(b"Content-Type", Span::new(b"application/json"));
    }
    let code = t.send(method);
    if method != Method::Get {
        t.end();
    }
    t.status(code);
    t.log(
        match method {
            Method::Auth => 7,
            Method::Create => 8,
            Method::Get => 9,
            Method::Put => 15,
        },
        code,
    );
    let result = status(method, code);
    let Request::Get(document, output) = request else {
        return result;
    };
    if result != 0 {
        t.end();
        return result;
    }
    let raw = t.response();
    let root = Json::parse(raw, MAX_DEPTH);
    t.end();
    if let Err(error) =
        root.and_then(|v| read_progress(document, output, v, t, account.server_type))
    {
        let code = match error {
            Error::Incomplete
                if raw
                    .iter()
                    .all(|b| matches!(b, b' ' | b'\t' | b'\r' | b'\n')) =>
            {
                1
            }
            Error::Incomplete => 2,
            Error::Syntax => 3,
            Error::Limit | Error::Sink => 4,
            Error::Depth => 5,
        };
        t.log(11, code);
        return 5;
    }
    0
}
pub fn error_string(error: u32) -> &'static [u8] {
    match error {
        0 => b"Success\0",
        1 => b"No credentials configured\0",
        2 => b"Network error\0",
        3 => b"Authentication failed\0",
        4 => b"Server error (try again later)\0",
        5 => b"JSON parse error\0",
        6 => b"No progress found\0",
        7 => "Not enough memory for sync — please retry\0".as_bytes(),
        _ => b"Unknown error\0",
    }
}
