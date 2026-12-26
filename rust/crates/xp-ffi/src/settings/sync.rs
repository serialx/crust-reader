//! The native store lends a locked JSON document and SDK string slots. Read
//! and write the credential schema directly against that loan.
#[cfg(any(not(feature = "app-test"), feature = "sd-font-catalog"))]
extern crate alloc;
use super::{Bytes, JsonOps, JsonPath, JsonQuery as Q, JsonWrite as W};
use core::{
    ffi::{c_void, CStr},
    ptr,
};
use xp_core::sync::{
    credentials::{behavior, Diagnostic, DEFAULT, LEGACY},
    json::{store_field as field, Model, Type, Value},
    mapping::Span,
};

type Encode = unsafe extern "C" fn(*mut c_void, Span) -> Span;

// Boot migration uses the SDK's existing scratch. Editor saves keep one
// fallible buffer, dropped before the output is finished and unlocked.
enum Source<'a> {
    Migration(&'a Model, Encode),
    #[cfg(any(not(feature = "app-test"), feature = "sd-font-catalog"))]
    Editor(&'a mut alloc::vec::Vec<u8>),
}

const FIELDS: [(&CStr, u32); 9] = [
    (c"username", field::USERNAME),
    (c"password_obf", field::PASSWORD),
    (c"serverUrl", field::SERVER_URL),
    (c"serverType", field::SERVER_TYPE),
    (c"matchMethod", field::MATCH_METHOD),
    (c"sendMetadata", field::SEND_METADATA),
    (c"syncClippings", field::SYNC_CLIPPINGS),
    (c"syncOnSleep", field::SYNC_ON_SLEEP),
    (c"syncBehavior", field::BEHAVIOR),
];

// Each encoded span expires at the next encode call. The writer copies it
// before taking another field, even on a refused append.
#[inline(never)]
unsafe fn write(doc: &JsonOps, mut source: Source<'_>) {
    doc.root_put(c"cfgVersion", W::Number, 3);
    let mut put = |path: &JsonPath, field| {
        let mut v = match &source {
            Source::Migration(m, _) => m.get(field),
            #[cfg(any(not(feature = "app-test"), feature = "sd-font-catalog"))]
            Source::Editor(_) => editor::xp_ko_store_read(ptr::null_mut(), field),
        };
        let kind = match field {
            field::PASSWORD | field::HEADER0_VALUE | field::HEADER1_VALUE => {
                v.text = match &mut source {
                    Source::Migration(m, encode) => encode(m.ctx, v.text),
                    #[cfg(any(not(feature = "app-test"), feature = "sd-font-catalog"))]
                    Source::Editor(scratch) => editor::encode(scratch, v.text),
                };
                W::String
            }
            _ if v.kind == Type::String as u32 => W::String,
            _ if v.kind == Type::Bool as u32 => W::Bool,
            _ => W::Number,
        };
        (doc.put)(
            doc.ctx,
            path,
            kind as u32,
            v.number as u64,
            Bytes {
                data: v.text.data,
                len: v.text.len,
            },
        );
    };
    for &(key, field) in &FIELDS {
        put(&JsonPath::root(key), field);
    }
    doc.root_put(c"headers", W::Array, 0);
    for i in 0..2 {
        let key = field::HEADER0_NAME + i as u32 * 2;
        put(&JsonPath::root(c"headers").field(i, c"name"), key);
        put(&JsonPath::root(c"headers").field(i, c"value_obf"), key + 1);
    }
}

/// # Safety
/// The model and its encoding scratch remain live until serialization ends.
#[no_mangle]
pub unsafe extern "C" fn xp_sync_store_save(doc: &JsonOps, m: &Model, encode: Encode) {
    write(doc, Source::Migration(m, encode));
}

// Keep the SDK value on one frame. The setter consumes the string
// before another lookup is allowed to reuse its scratch.
#[inline(never)]
fn set_text(m: &Model, field: u32, text: Bytes) {
    let kind = match field {
        field::HEADER0_VALUE | field::HEADER1_VALUE => Type::Secret,
        _ => Type::String,
    };
    m.set(
        field,
        Value {
            kind: kind as u32,
            number: 0,
            real: 0.0,
            text: Span {
                data: text.data,
                len: text.len,
            },
            valid: 1,
        },
    );
}

// Both queries are observable, including for missing or invalid fields.
unsafe fn option(doc: &JsonOps, key: &'static CStr, default: u8) -> u8 {
    let valid = doc.root_num(key, Q::IsU8, 0);
    let n = doc.root_num(key, Q::U8, 0);
    if valid != 0 {
        n as u8
    } else {
        default
    }
}

/// # Safety
/// The locked input, the native password and base scratch and the SDK
/// callbacks remain valid for the call. Each setter copies its input.
#[no_mangle]
pub unsafe extern "C" fn xp_sync_store_load(
    doc: &JsonOps,
    m: &Model,
    resave: u8,
    diag: Diagnostic,
) -> u8 {
    let mut resave = resave != 0;
    let log = |event, value: u8| {
        if let Some(report) = diag {
            report(m.ctx, event, u32::from(value));
        }
    };
    let set = |f, n: u8| m.set(f, Value::num(Type::U8, i64::from(n)));
    set_text(m, field::USERNAME, doc.root_text(c"username"));
    m.set(field::PASSWORD, m.get(field::EXTRACTED_PASSWORD));
    set_text(m, field::SERVER_URL, doc.root_text(c"serverUrl"));
    let version = option(doc, c"cfgVersion", 1);
    if version < 2 {
        if m.get(field::SERVER_URL).text.len == 0
            && m.get(field::USERNAME).text.len != 0
            && m.get(field::PASSWORD).text.len != 0
        {
            log(1, 0);
            m.set(field::SERVER_URL, Value::string(LEGACY));
        }
        resave = true;
    }
    if version < 3 || doc.root_num(c"serverType", Q::Null, 0) != 0 {
        let base = m.get(field::BASE_URL).text;
        let default = base.len == DEFAULT.len()
            && core::slice::from_raw_parts(base.data, base.len) == DEFAULT;
        set(field::SERVER_TYPE, u8::from(!default));
        resave = true;
    } else {
        let n = doc.root_num(c"serverType", Q::ConvertedU8, 0) as u8;
        if n > 2 {
            log(2, n);
            resave = true;
        }
        set(
            field::SERVER_TYPE,
            xp_core::sync::credentials::server_type(n),
        );
    }
    let method = option(doc, c"matchMethod", 0);
    if method > 1 {
        log(3, method);
    }
    set(field::MATCH_METHOD, u8::from(method == 1));
    for &(name, key) in &FIELDS[5..8] {
        set(key, doc.root_num(name, Q::Bool, 0) as u8);
    }
    let rows = doc.root_num(c"headers", Q::ArraySize, 0) as usize;
    for i in 0..rows.min(2) {
        let key = field::HEADER0_NAME + i as u32 * 2;
        let header = JsonPath::root(c"headers");
        set_text(m, key, doc.text(&header.field(i, c"name")));
        set_text(m, key + 1, doc.text(&header.field(i, c"value_obf")));
    }
    let missing = doc.root_num(c"syncBehavior", Q::Null, 0) != 0;
    let choice = option(doc, c"syncBehavior", 0);
    if choice > 1 {
        log(4, choice);
    }
    set(field::BEHAVIOR, behavior(choice));
    (resave || missing || choice > 1).into()
}

#[cfg(any(not(feature = "app-test"), feature = "sd-font-catalog"))]
pub(crate) mod editor {
    extern crate alloc;
    use super::super::{wifi, wire, PersistOps};
    use super::*;
    use alloc::vec::Vec;
    use core::mem::MaybeUninit;
    unsafe extern "C" {
        pub(super) fn xp_ko_store_read(ctx: *mut c_void, field: u32) -> Value;
        fn xp_ko_store_assign(field: u32, value: u8, bytes: Span);
        fn xp_ko_save_begin(p: *mut usize, sink: *mut wire::OutputSink, file: *mut PersistOps);
        fn xp_ko_save_end(p: *mut usize, ok: bool);
    }
    pub(crate) fn number(field: u32) -> u8 {
        use xp_core::sync::json::store_field as key;
        let index = match field {
            key::SERVER_TYPE..=key::BEHAVIOR => field - key::SERVER_TYPE,
            key::SYNC_ON_SLEEP => 5,
            _ => return 0,
        };
        // SAFETY: copy just the selected byte before the next editor mutation.
        // Host fixtures provide their own account through the existing ABI.
        unsafe {
            if cfg!(target_os = "none") {
                crate::sync::options()[index as usize]
            } else {
                xp_ko_store_read(ptr::null_mut(), field).number as u8
            }
        }
    }
    // The caller must finish copying before the next edit of the account.
    pub(crate) unsafe fn text<'a>(field: u32) -> &'a [u8] {
        let s = xp_ko_store_read(ptr::null_mut(), field).text;
        if s.len == 0 {
            &[]
        } else {
            core::slice::from_raw_parts(s.data, s.len)
        }
    }
    pub(crate) fn set(field: u32, value: u8, bytes: &[u8]) {
        unsafe { xp_ko_store_assign(field, value, Span::new(bytes)) }
    }
    pub(super) unsafe fn encode(out: &mut Vec<u8>, plain: Span) -> Span {
        let bytes = if plain.len == 0 {
            &[]
        } else {
            core::slice::from_raw_parts(plain.data, plain.len)
        };
        if wifi::encode(bytes, out) {
            Span::new(out)
        } else {
            Span {
                data: ptr::null(),
                len: usize::MAX,
            }
        }
    }
    // beginReaderSave holds the credential lock and file sink through
    // mkdir, writer completion and the synchronous write, including failure.
    #[inline(never)]
    pub(crate) fn save() {
        let mut slot = MaybeUninit::<[usize; 12]>::uninit();
        let p = slot.as_mut_ptr().cast();
        let mut sink = MaybeUninit::uninit();
        let mut file = MaybeUninit::uninit();
        let mut output = MaybeUninit::uninit();
        let mut ops = MaybeUninit::uninit();
        // SAFETY: begin initializes both loans. The slot and output remain live
        // through finish, and end releases the file lock even on write failure.
        unsafe {
            xp_ko_save_begin(p, sink.as_mut_ptr(), file.as_mut_ptr());
            let sink = sink.assume_init_ref();
            wire::xp_store_output(output.as_mut_ptr(), sink.ctx, sink.append, ops.as_mut_ptr());
            let json = ops.assume_init_ref();
            {
                let mut encoded = Vec::<u8>::new();
                write(json, Source::Editor(&mut encoded));
            }
            let ok = file
                .assume_init_ref()
                .save(|| wire::xp_store_output_finish(json));
            xp_ko_save_end(p, ok);
        }
    }

    #[cfg(all(feature = "app-test", not(target_os = "none")))]
    #[no_mangle]
    extern "C" fn xp_test_ko_save() {
        save()
    }
}
