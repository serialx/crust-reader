// SAFETY(unsafe_code): Frozen crust.8 reference borrows the original C++ model, transport and response spans.
//! KOSync request/response policy; HTTP, crypto, and model access remain leaves.
use crate::json::Value as Json;
use core::ffi::c_void;
use xp_core::json::{
    number,
    parse_number::Number,
    reader::{Error, Kind, MAX_DEPTH},
    write_string,
};
use xp_core::sync::json::protocol_field as field;
use xp_core::sync::{
    json::{Model, Type, Value},
    mapping::Span,
};
#[repr(u32)]
#[derive(Clone, Copy)]
pub enum Op {
    Status,
    UrlReset,
    UrlAppend,
    Heap,
    Insecure,
    Begin,
    Header,
    Get,
    Post,
    Put,
    End,
    AppendBody,
    Response,
}
#[repr(C)]
pub struct Transport {
    pub ctx: *mut c_void,
    pub call: unsafe extern "C" fn(*mut c_void, u32, Span, Value) -> Value,
    pub diagnostic: Option<unsafe extern "C" fn(*mut c_void, u32, i32)>,
}
impl Transport {
    fn call(&self, op: Op, key: &[u8], v: Value) -> Value {
        unsafe { (self.call)(self.ctx, op as u32, Span::new(key), v) }
    }
    #[inline(never)]
    fn simple(&self, op: Op) -> Value {
        self.call(op, &[], Value::num(Type::I64, 0))
    }
    fn log(&self, event: u32, n: i32) {
        if let Some(f) = self.diagnostic {
            unsafe {
                f(self.ctx, event, n);
            }
        }
    }
    fn header(&self, key: &[u8], v: Value) {
        self.call(Op::Header, key, v);
    }
}
fn string(s: &[u8]) -> Value {
    Value::string(s)
}
unsafe fn bytes<'a>(v: Value) -> &'a [u8] {
    if v.text.len == 0 {
        &[]
    } else {
        core::slice::from_raw_parts(v.text.data, v.text.len)
    }
}
fn custom(t: &Transport, m: &Model) {
    for i in 0..2 {
        let key = m.get(4 + i * 2);
        if key.text.len > 0 {
            t.header(unsafe { bytes(key) }, m.get(5 + i * 2));
        }
    }
}
fn auth(t: &Transport, m: &Model) {
    t.header(b"Accept", string(b"application/vnd.koreader.v1+json"));
    t.header(b"x-auth-user", m.get(field::USERNAME));
    t.header(b"x-auth-key", m.get(field::MD5));
    t.header(b"Authorization", m.get(field::BASIC));
}
struct Body<'a>(&'a Transport);
impl Body<'_> {
    fn append(&self, part: &[u8]) -> Result<(), Error> {
        self.0.call(Op::AppendBody, part, string(&[]));
        Ok(())
    }

    fn field(&self, prefix: &[u8], v: Value) -> Result<(), Error> {
        self.append(prefix)?;
        let mut buf = [0; 32];
        if v.kind == Type::String as u32 {
            if v.text.len > xp_core::json::reader::MAX_RETAINED_STRING_BYTES {
                return self.append(b"null");
            }
            write_string(unsafe { bytes(v) }, |p| self.append(p))
        } else if v.kind == Type::F32 as u32 {
            self.append(number::float(v.real as f32, &mut buf))
        } else {
            if v.number < 0 {
                self.append(b"-")?;
            }
            self.append(number::integer(v.number.unsigned_abs(), &mut buf))
        }
    }
}

fn write_request(method: u32, m: &Model, t: &Transport) -> Result<(), Error> {
    let body = Body(t);
    if method == 1 {
        body.field(br#"{"username":"#, m.get(field::USERNAME))?;
        body.field(br#","password":"#, m.get(field::MD5))?;
        return body.append(b"}");
    }
    body.field(br#"{"document":"#, m.get(field::DOCUMENT))?;
    let server = m.get(field::SERVER_TYPE).number;
    if m.get(field::HAS_METADATA).number != 0 {
        body.field(br#","metadata":{"filename":"#, m.get(field::FILENAME))?;
        body.field(br#","title":"#, m.get(field::TITLE))?;
        body.field(br#","authors":"#, m.get(field::AUTHORS))?;
        let optional = [
            (b"isbn".as_slice(), field::ISBN),
            (b"asin", field::ASIN),
            (b"series", field::SERIES),
            (b"series_index", field::SERIES_INDEX),
        ];
        let mut present = [false; 4];
        if server == 2 {
            for (i, (key, field)) in optional.into_iter().enumerate() {
                let value = m.get(field);
                present[i] = if field == field::SERIES_INDEX {
                    value.valid != 0
                } else {
                    value.text.len != 0
                };
                if present[i] {
                    body.append(b",")?;
                    write_string(key, |p| body.append(p))?;
                    body.field(b":", value)?;
                }
            }
        }
        let extra = m.get(field::EXTRA_JSON);
        let raw = unsafe { bytes(extra) };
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
                        .any(|(&(k, _), used)| used && k == name)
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
    body.field(br#","progress":"#, m.get(field::PROGRESS))?;
    body.field(br#","percentage":"#, m.get(field::PERCENTAGE))?;
    body.append(br#","device":"CrossPoint","device_id":"crosspoint-reader""#)?;
    if m.get(field::HAS_POSITION).number != 0 && server != 1 {
        body.field(br#","position":{"pctQ":"#, m.get(field::PCT_Q))?;
        body.field(br#","spine":"#, m.get(field::SPINE))?;
        body.field(br#","page":"#, m.get(field::PAGE))?;
        body.field(br#","pages":"#, m.get(field::PAGES))?;
        let para = m.get(field::PARAGRAPH);
        if para.valid != 0 {
            body.field(br#","para":"#, para)?;
        }
        let path = m.get(field::XPATH);
        if path.text.len > 0 && path.text.len <= 120 {
            body.field(br#","xpath":"#, path)?;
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

fn read_progress(root: Json<'_>, m: &Model, t: &Transport) -> Result<(), Error> {
    // Decode fallible strings before the first model mutation.
    let text = |key: &[u8]| root.member(key).converted_text().map_err(|_| Error::Sink);
    let progress = text(b"progress")?;
    let device = text(b"device")?;
    let device_id = text(b"device_id")?;
    let pos = root.member(b"position");
    let has_pos = m.get(field::SERVER_TYPE).number != 1 && pos.kind == Kind::Object;
    let path = pos
        .member(b"xpath")
        .string_or_empty()
        .map_err(|_| Error::Sink)?;
    m.set(field::DOCUMENT, m.get(field::DOCUMENT));
    m.set(field::PROGRESS, string(&progress));
    let mut pct = Value::num(Type::F32, 0);
    pct.real = root
        .member(b"percentage")
        .coerced_number()
        .map_or(0.0, |n| f64::from(n.percentage()));
    m.set(field::PERCENTAGE, pct);
    m.set(field::DEVICE, string(&device));
    m.set(field::DEVICE_ID, string(&device_id));
    m.set(
        field::TIMESTAMP,
        Value::num(
            Type::I64,
            integral(root.member(b"timestamp"), i64::MIN, i64::MAX),
        ),
    );
    m.set(field::HAS_POSITION, Value::num(Type::Bool, has_pos.into()));
    if has_pos {
        for (key, field, kind, max) in [
            (b"pctQ".as_slice(), field::PCT_Q, Type::U32, u32::MAX as i64),
            (b"spine", field::SPINE, Type::U16, u16::MAX as i64),
            (b"page", field::PAGE, Type::U16, u16::MAX as i64),
            (b"pages", field::PAGES, Type::U16, u16::MAX as i64),
        ] {
            let n = integral(pos.member(key), 0, max);
            m.set(
                field,
                Value::num(kind, if field == field::PAGES { n.max(1) } else { n }),
            );
        }
        let para = integral(pos.member(b"para"), 0, u16::MAX as i64);
        if para > 0 {
            m.set(field::PARAGRAPH, Value::num(Type::U16, para));
        }
        m.set(
            field::XPATH,
            string(path.split(|&b| b == 0).next().unwrap_or_default()),
        );
        t.log(12, para as i32);
    }
    t.log(13, 0);
    Ok(())
}

fn status(method: u32, code: i32) -> u32 {
    if code <= 0 {
        return 2;
    }
    if method == 2 && code == 204 {
        return 6;
    }
    if (200..300).contains(&code) {
        return 0;
    }
    if method == 1 {
        return if code == 402 { 8 } else { 4 };
    }
    if code == 401 {
        return 3;
    }
    if method == 2 && code == 404 {
        return 6;
    }
    4
}
pub fn run(method: u32, m: &Model, t: &Transport) -> u32 {
    t.call(Op::Status, &[], Value::num(Type::I64, 0));
    if m.get(field::USERNAME).text.len == 0 || m.get(field::PASSWORD).text.len == 0 {
        t.log(0, 0);
        return 1;
    }
    let server = t.simple(Op::UrlReset);
    let (base, prefix) = xp_core::sync::credentials::base_url(unsafe { bytes(server) });
    if prefix {
        t.call(Op::UrlAppend, b"http://", string(&[]));
    }
    t.call(Op::UrlAppend, base, string(&[]));
    let endpoint: &[u8] = match method {
        0 => b"/users/auth",
        1 => b"/users/create",
        2 => b"/syncs/progress/",
        _ => b"/syncs/progress",
    };
    t.call(Op::UrlAppend, endpoint, string(&[]));
    if method == 2 {
        t.call(
            Op::UrlAppend,
            unsafe { bytes(m.get(field::DOCUMENT)) },
            string(&[]),
        );
        t.call(
            Op::UrlAppend,
            b"?position_kinds=locator,percentage",
            string(&[]),
        );
    }
    t.log(1 + method, 0);
    let heap = t.simple(Op::Heap);
    if heap.number < 35000 || heap.real < 20000.0 {
        t.log(5, 0);
        return 7;
    }
    if method == 1 || method == 3 {
        if write_request(method, m, t).is_err() {
            return 7;
        }
        if method == 3 {
            t.log(14, 0);
        }
    }
    t.simple(Op::Insecure);
    if t.simple(Op::Begin).number == 0 {
        t.log(6, 0);
        return 2;
    }
    custom(t, m);
    if method == 1 {
        t.header(b"Accept", string(b"application/vnd.koreader.v1+json"));
    } else {
        auth(t, m);
    }
    if method == 1 || method == 3 {
        t.header(b"Content-Type", string(b"application/json"));
    }
    let code = t
        .simple(match method {
            1 => Op::Post,
            3 => Op::Put,
            _ => Op::Get,
        })
        .number as i32;
    if method != 2 {
        t.simple(Op::End);
    }
    t.call(Op::Status, &[], Value::num(Type::I64, code as i64));
    t.log(
        match method {
            0 => 7,
            1 => 8,
            2 => 9,
            _ => 15,
        },
        code,
    );
    let result = status(method, code);
    if method != 2 {
        return result;
    }
    if result != 0 {
        t.simple(Op::End);
        return result;
    }
    // The SDK owns this buffer for the session, including after end() closes the socket.
    let response = t.simple(Op::Response);
    let raw = unsafe { bytes(response) };
    let root = Json::parse(raw, MAX_DEPTH);
    t.simple(Op::End);
    if let Err(error) = root.and_then(|value| read_progress(value, m, t)) {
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
