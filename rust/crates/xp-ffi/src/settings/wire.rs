//! Borrowed SD document and streaming output used by the existing store schemas.
extern crate alloc;
use super::{Bytes, JsonOps, JsonPath, JsonQuery, JsonWrite};
use crate::{json::Value, saved_json};
use alloc::vec::Vec;
use core::{
    ffi::{c_char, c_void, CStr},
    ptr,
};
use xp_core::json::{
    number,
    reader::{Error, Kind, MAX_RETAINED_STRING_BYTES},
    write_string,
};

unsafe fn key<'a>(p: *const c_char) -> &'a [u8] {
    CStr::from_ptr(p).to_bytes()
}
fn bytes(p: &[u8]) -> Bytes {
    Bytes {
        data: p.as_ptr(),
        len: p.len(),
    }
}
fn empty() -> Bytes {
    Bytes {
        data: b"\0".as_ptr(),
        len: 0,
    }
}

#[derive(Clone, Copy)]
struct Cursor<'a> {
    array: &'a [u8],
    rest: &'a [u8],
    next: usize,
    last: Value<'a>,
}
impl<'a> Cursor<'a> {
    fn new(root: Value<'a>) -> Self {
        Self {
            array: &[],
            rest: &[],
            next: 0,
            last: root,
        }
    }
    fn at(&mut self, array: Value<'a>, index: usize) -> Option<Value<'a>> {
        if array.kind != Kind::Array {
            return None;
        }
        let same = self.array.as_ptr() == array.bytes.as_ptr();
        if same && index.checked_add(1) == Some(self.next) {
            return Some(self.last);
        }
        if !same || index < self.next {
            self.array = array.bytes;
            self.rest = &array.bytes[1..array.bytes.len() - 1];
            self.next = 0;
        }
        while self.next <= index {
            self.last = array.take_value(&mut self.rest)?;
            self.next += 1;
        }
        Some(self.last)
    }
}
// Settings query dozens of root keys. Keep their opening quote offsets only
// while loading, so each lookup parses just the matching value.
fn settings_offsets(root: Value<'_>) -> Vec<u16> {
    const LIMIT: usize = 96;
    let mut offsets = Vec::new();
    if root.kind != Kind::Object
        || root.bytes.len() > u16::MAX as usize
        || offsets.try_reserve_exact(LIMIT).is_err()
    {
        return offsets;
    }
    for (key, _) in root.members() {
        // Escaped names require decoded comparison, including duplicate keys.
        if offsets.len() == LIMIT || key.bytes.contains(&b'\\') {
            return Vec::new();
        }
        offsets.push((key.bytes.as_ptr() as usize - root.bytes.as_ptr() as usize) as u16);
    }
    offsets
}

struct Input<'a> {
    offsets: Vec<u16>,
    root: Value<'a>,
    rows: [Cursor<'a>; 2],
    text: Vec<u8>,
    root_key: *const c_char,
    root_value: Value<'a>,
    field_key: *const c_char,
    field_owner: *const u8,
    field_value: Value<'a>,
}
impl<'a> Input<'a> {
    fn member(&self, key: &[u8]) -> Value<'a> {
        if self.offsets.is_empty() {
            return self.root.member(key);
        }
        // Last duplicate wins, as in Value::member.
        for &offset in self.offsets.iter().rev() {
            let rest = &self.root.bytes[usize::from(offset) + 1..];
            let Some(end) = rest.iter().position(|&b| b == b'"') else {
                return self.root.member(key);
            };
            if &rest[..end] == key {
                return self
                    .root
                    .take_value(&mut &rest[end + 1..])
                    .unwrap_or_else(|| self.root.member(key));
            }
        }
        Value::from_span(&[], Default::default())
    }
    unsafe fn get(&mut self, p: &JsonPath) -> Option<Value<'a>> {
        if !p.static_keys || self.root_key != p.key {
            self.root_value = self.member(key(p.key));
            self.root_key = if p.static_keys { p.key } else { ptr::null() };
        }
        let mut v = self.root_value;
        if p.index != usize::MAX {
            v = self.rows[0].at(v, p.index)?;
        }
        if !p.field.is_null() {
            if !p.static_keys || self.field_key != p.field || self.field_owner != v.bytes.as_ptr() {
                self.field_value = v.member(key(p.field));
                self.field_key = if p.static_keys { p.field } else { ptr::null() };
                self.field_owner = v.bytes.as_ptr();
            }
            v = self.field_value;
        }
        if p.subindex != usize::MAX {
            v = self.rows[1].at(v, p.subindex)?;
        }
        if !p.subfield.is_null() {
            v = v.member(key(p.subfield));
        }
        Some(v)
    }
}
unsafe extern "C" fn get_number(
    ctx: *mut c_void,
    p: *const JsonPath,
    mode: u32,
    fallback: u64,
) -> u64 {
    let input = &mut *ctx.cast::<Input>();
    let v = input
        .get(&*p)
        .unwrap_or_else(|| Value::from_span(&[], Default::default()));
    let unsigned = v.uint();
    let fits = |max| unsigned.filter(|&n| n <= max);
    match mode {
        x if x == JsonQuery::Null as u32 => (v.kind == Kind::Null).into(),
        x if x == JsonQuery::ArraySize as u32 => v.elements().count() as u64,
        x if x == JsonQuery::U8 as u32 => fits(255).unwrap_or(fallback),
        x if x == JsonQuery::U16 as u32 => fits(65535).unwrap_or(fallback),
        x if x == JsonQuery::U32 as u32 => fits(u32::MAX.into()).unwrap_or(fallback),
        x if x == JsonQuery::IsU8 as u32 => fits(255).is_some().into(),
        x if x == JsonQuery::IsU16 as u32 => fits(65535).is_some().into(),
        x if x == JsonQuery::IsU32 as u32 => fits(u32::MAX.into()).is_some().into(),
        x if x == JsonQuery::IsUsize as u32 => fits(usize::MAX as u64).is_some().into(),
        x if x == JsonQuery::IsInt as u32 => v
            .integer()
            .and_then(|n| i32::try_from(n).ok())
            .is_some()
            .into(),
        x if x == JsonQuery::Int as u32 => v.coerced_i32() as u64,
        x if x == JsonQuery::Usize as u32 => fits(usize::MAX as u64).unwrap_or(0),
        x if x == JsonQuery::ConvertedU8 as u32 => v.coerced_number().map_or(0, |n| {
            use xp_core::json::parse_number::Number;
            let f = match n {
                Number::Float(f) => f64::from(f),
                Number::Double(f) => f,
                _ => return u64::from(n.unsigned(255)),
            };
            if (0.0..=255.0).contains(&f) {
                f as u64
            } else {
                0
            }
        }),
        x if x == JsonQuery::Bool as u32 => {
            if let Kind::Bool(b) = v.kind {
                b.into()
            } else {
                fallback
            }
        }
        x if x == JsonQuery::IsString as u32 => (v.kind == Kind::String).into(),
        _ => fallback,
    }
}
unsafe extern "C" fn get_text(ctx: *mut c_void, p: *const JsonPath) -> Bytes {
    let input = &mut *ctx.cast::<Input>();
    let Some(v) = input.get(&*p) else {
        return empty();
    };
    if v.kind != Kind::String {
        return empty();
    }
    input.text.clear();
    v.cstring(|part| input.text.extend_from_slice(part))
        .expect("validated store string");
    input.text.push(0);
    bytes(&input.text[..input.text.len() - 1])
}

/// Reserve one writable span in a settings save. A null result is an append failure.
pub(super) use crust_sys::SettingsSpan as Span;

// Only the settings writer uses this path. Give ordinary runs exactly the
// same append boundaries as write_content, copying into the sink itself.
// This avoids borrowing the published array or staging a 128-byte name.
#[inline(never)]
pub(super) unsafe fn name(
    json: &JsonOps,
    key: &CStr,
    settings: &crust_app::settings::Settings<'_>,
    field: crust_app::settings::store::values::Field,
    reserve: Span,
) {
    let out = &mut *json.ctx.cast::<Output>();
    out.close(1);
    out.field(key.to_bytes());
    out.raw(b"\"");
    let mut start = 0;
    for i in 0..=field.len() {
        let byte = settings.name_byte(field, i);
        if !matches!(byte, 0..=31 | b'"' | b'\\') {
            continue;
        }
        if out.ok && start < i {
            let dest = reserve(out.ctx, i - start);
            if dest.is_null() {
                out.ok = false;
            } else {
                for j in start..i {
                    dest.add(j - start).write(settings.name_byte(field, j));
                }
            }
        }
        if byte == 0 {
            break;
        }
        let _ = xp_core::json::write_content(&[byte], &mut |s| {
            out.raw(s);
            Ok::<_, core::convert::Infallible>(())
        });
        start = i + 1;
    }
    out.raw(b"\"");
}

type Sink = unsafe extern "C" fn(*mut c_void, *const u8, usize) -> bool;
#[repr(C)]
pub struct OutputSink {
    pub(super) ctx: *mut c_void,
    pub(super) append: Sink,
}

impl OutputSink {
    pub unsafe fn write(&self, emit: impl FnOnce(&JsonOps)) -> bool {
        let mut storage = core::mem::MaybeUninit::uninit();
        let mut ops = core::mem::MaybeUninit::uninit();
        xp_store_output(
            storage.as_mut_ptr(),
            self.ctx,
            self.append,
            ops.as_mut_ptr(),
        );
        emit(ops.assume_init_ref());
        xp_store_output_finish(ops.assume_init_ref())
    }
}

struct Output {
    ctx: *mut c_void,
    append: Sink,
    ok: bool,
    depth: usize,
    used: u8,
    indices: [usize; 2],
}
impl Output {
    fn raw(&mut self, p: &[u8]) {
        if self.ok {
            self.ok = unsafe { (self.append)(self.ctx, p.as_ptr(), p.len()) };
        }
    }
    fn quoted(&mut self, p: &[u8]) {
        let _ = write_string(p, |s| {
            self.raw(s);
            Ok::<_, core::convert::Infallible>(())
        });
    }
    fn close(&mut self, target: usize) {
        while self.depth > target {
            self.raw(if self.depth % 2 == 0 { b"]" } else { b"}" });
            self.used &= !(1 << self.depth);
            self.depth -= 1;
        }
    }
    fn next(&mut self) {
        if self.used & (1 << self.depth) != 0 {
            self.raw(b",");
        }
        self.used |= 1 << self.depth;
    }
    fn field(&mut self, k: &[u8]) {
        self.next();
        self.quoted(k);
        self.raw(b":");
    }
    fn row(&mut self, level: usize, i: usize) {
        let d = 2 + level * 2;
        if self.depth < d + 1 || self.indices[level] != i {
            self.close(d);
            self.next();
            self.raw(b"{");
            self.depth = d + 1;
            self.indices[level] = i;
        }
    }
    unsafe fn put(&mut self, p: &JsonPath, kind: u32, n: u64, text: Bytes) {
        // A nonempty secret whose native encoding failed has no bytes to write.
        if text.data.is_null() && text.len != 0 {
            self.ok = false;
            return;
        }
        if p.index == usize::MAX {
            self.close(1);
            self.field(key(p.key));
        } else {
            self.row(0, p.index);
            if p.subindex == usize::MAX {
                self.close(3);
                self.field(key(p.field));
            } else if p.subfield.is_null() {
                self.close(4);
                self.next();
            } else {
                self.row(1, p.subindex);
                self.field(key(p.subfield));
            }
        }
        if kind == JsonWrite::Array as u32 {
            self.raw(b"[");
            self.depth += 1;
        } else if kind == JsonWrite::Bool as u32 {
            self.raw(if n == 0 { b"false" } else { b"true" });
        } else if kind == JsonWrite::Number as u32 {
            self.raw(number::integer(n, &mut [0; 32]));
        } else if kind == JsonWrite::String as u32 && text.len > MAX_RETAINED_STRING_BYTES {
            self.raw(b"null");
        } else {
            self.quoted(if text.len == 0 {
                &[]
            } else {
                core::slice::from_raw_parts(text.data, text.len)
            });
        }
    }
}
unsafe extern "C" fn put(ctx: *mut c_void, p: *const JsonPath, k: u32, n: u64, v: Bytes) {
    (*ctx.cast::<Output>()).put(&*p, k, n, v)
}
extern "C" fn unused_read(_: *mut c_void, _: *const JsonPath, _: u32, d: u64) -> u64 {
    d
}
extern "C" fn unused_text(_: *mut c_void, _: *const JsonPath) -> Bytes {
    empty()
}
extern "C" fn unused_put(_: *mut c_void, _: *const JsonPath, _: u32, _: u64, _: Bytes) {}

#[repr(C)]
pub struct Storage([usize; 40]);
#[repr(C)]
pub struct OutputStorage([usize; 8]);
const _: () = assert!(size_of::<OutputStorage>() >= size_of::<Output>());
const _: () = assert!(
    size_of::<Storage>() >= size_of::<Input>()
        && align_of::<Storage>() >= align_of::<Input>()
        && size_of::<Storage>() >= size_of::<Output>()
);

/// # Safety
/// Raw bytes remain readable until close. Output points to caller-owned ABI storage.
#[no_mangle]
pub unsafe extern "C" fn xp_store_input(
    storage: *mut Storage,
    path: *const c_char,
    raw: Bytes,
    ops: *mut JsonOps,
) -> u32 {
    let raw = if raw.len == 0 {
        &[]
    } else {
        core::slice::from_raw_parts(raw.data, raw.len)
    };
    let name = key(path).rsplit(|b| *b == b'/').next().unwrap_or_default();
    let root = match saved_json::parse(raw, saved_json::store_paths(name)) {
        Ok(v) => v,
        Err(Error::Incomplete) => return 2,
        Err(Error::Syntax) => return 3,
        Err(Error::Depth) => return 5,
        Err(_) => return 4,
    };
    // Native codecs need NUL termination. Reserve once before mutating any model.
    let mut maximum = 0;
    if root.kind == Kind::Object {
        let mut i = 0;
        while i < raw.len() {
            if raw[i] != b'"' {
                i += 1;
                continue;
            }
            i += 1;
            let start = i;
            while i < raw.len() && raw[i] != b'"' {
                if raw[i] == b'\\' {
                    i += 1;
                }
                i += 1;
            }
            maximum = maximum.max(i - start);
            i += 1;
        }
    }
    let mut text = Vec::new();
    if text.try_reserve_exact(maximum + 1).is_err() {
        return 4;
    }
    let ctx = storage.cast();
    ptr::write(
        ctx,
        Input {
            offsets: if name == b"settings.json" {
                settings_offsets(root)
            } else {
                Vec::new()
            },
            root,
            rows: [Cursor::new(root); 2],
            text,
            root_key: ptr::null(),
            root_value: root,
            field_owner: ptr::null(),
            field_key: ptr::null(),
            field_value: root,
        },
    );
    ops.write(JsonOps {
        ctx: ctx.cast(),
        number: get_number,
        text: get_text,
        put: unused_put,
    });
    0
}
#[no_mangle]
pub unsafe extern "C" fn xp_store_input_close(storage: *mut Storage) {
    ptr::drop_in_place(storage.cast::<Input>());
}
#[no_mangle]
pub unsafe extern "C" fn xp_store_output(
    storage: *mut OutputStorage,
    ctx: *mut c_void,
    append: Sink,
    ops: *mut JsonOps,
) {
    let p = storage.cast::<Output>();
    p.write(Output {
        ctx,
        append,
        ok: true,
        depth: 1,
        used: 0,
        indices: [usize::MAX; 2],
    });
    (*p).raw(b"{");
    ops.write(JsonOps {
        ctx: p.cast(),
        number: unused_read,
        text: unused_text,
        put,
    });
}
#[no_mangle]
pub unsafe extern "C" fn xp_store_output_finish(ops: &JsonOps) -> bool {
    let out = &mut *ops.ctx.cast::<Output>();
    out.close(0);
    out.ok
}
