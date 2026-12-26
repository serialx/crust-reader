//! Adapt the KOReader credential schema's root and two header rows to the store wire.
use super::{Bytes, JsonOps, JsonPath, JsonQuery as Q, JsonWrite as W};
use core::{
    ffi::{c_char, c_void, CStr},
    ptr,
};
use xp_core::sync::{
    credentials,
    json::{Json, Model, Read, Type, Value},
    mapping::Span,
};

type Encode = unsafe extern "C" fn(*mut c_void, Span) -> Span;
struct Document<'a> {
    doc: &'a JsonOps,
    row: usize,
    encode: Option<Encode>,
    model: *mut c_void,
}
impl Document<'_> {
    fn path(&self, slot: u32, k: *const c_char) -> JsonPath {
        let mut path = JsonPath::root(c"headers");
        if slot == 0 {
            path.key = k;
        } else {
            path.index = self.row;
            path.field = k;
        }
        path
    }
    fn ops(&mut self) -> Json {
        Json {
            ctx: (self as *mut Self).cast(),
            get,
            set,
            select,
            count,
            key: unused_key,
        }
    }
}
unsafe extern "C" fn get(raw: *mut c_void, slot: u32, key: *const c_char, mode: u32) -> Value {
    let d = &*raw.cast::<Document>();
    let p = d.path(slot, key);
    if mode == Read::CString as u32 {
        let s = d.doc.text(&p);
        return Value {
            kind: Type::String as u32,
            number: 0,
            real: 0.0,
            text: Span {
                data: s.data,
                len: s.len,
            },
            valid: 1,
        };
    }
    let mut v = Value::num(Type::U8, 0);
    if mode == Read::U8Default as u32 {
        v.valid = d.doc.num(&p, Q::IsU8, 0) as u8;
        v.number = d.doc.num(&p, Q::U8, 0) as i64;
    } else {
        let q = if mode == Read::Bool as u32 {
            Q::Bool
        } else if mode == Read::Null as u32 {
            Q::Null
        } else {
            Q::ConvertedU8
        };
        v.number = d.doc.num(&p, q, 0) as i64;
    }
    v
}
unsafe extern "C" fn set(raw: *mut c_void, slot: u32, key: *const c_char, mut v: Value) {
    let d = &*raw.cast::<Document>();
    let path = d.path(slot, key);
    let kind = if v.kind == Type::Secret as u32 {
        v.text = (d.encode.unwrap())(d.model, v.text);
        W::String
    } else if v.kind == Type::String as u32 {
        W::String
    } else if v.kind == Type::Bool as u32 {
        W::Bool
    } else {
        W::Number
    };
    (d.doc.put)(
        d.doc.ctx,
        &path,
        kind as u32,
        v.number as u64,
        Bytes {
            data: v.text.data,
            len: v.text.len,
        },
    );
}
unsafe extern "C" fn select(
    raw: *mut c_void,
    from: u32,
    key: *const c_char,
    index: usize,
    _: u32,
    kind: u32,
) {
    let d = &mut *raw.cast::<Document>();
    if from == 0 && kind == 2 {
        debug_assert_eq!(CStr::from_ptr(key), c"headers");
        d.doc.put(&JsonPath::root(c"headers"), W::Array, 0);
    } else if from == 1 {
        d.row = index;
    }
}
unsafe extern "C" fn count(raw: *mut c_void, _: u32) -> usize {
    (*raw.cast::<Document>())
        .doc
        .num(&JsonPath::root(c"headers"), Q::ArraySize, 0) as usize
}
unsafe extern "C" fn unused_key(_: *mut c_void, _: u32, _: usize) -> *const c_char {
    ptr::null()
}
#[no_mangle]
pub unsafe extern "C" fn xp_sync_store_save(j: &JsonOps, m: &Model, encode: Encode) {
    let mut d = Document {
        doc: j,
        row: 0,
        model: m.ctx,
        encode: Some(encode),
    };
    credentials::save(&d.ops(), m);
}
#[no_mangle]
pub unsafe extern "C" fn xp_sync_store_load(
    j: &JsonOps,
    m: &Model,
    resave: u8,
    diag: credentials::Diagnostic,
) -> u8 {
    let mut d = Document {
        doc: j,
        row: 0,
        model: m.ctx,
        encode: None,
    };
    credentials::load(&d.ops(), m, resave != 0, diag).into()
}

#[cfg(any(not(feature = "app-test"), feature = "sd-font-catalog"))]
pub(crate) mod editor {
    extern crate alloc;
    use super::super::{wifi, wire, PersistOps};
    use super::*;
    use alloc::vec::Vec;
    use core::mem::MaybeUninit;
    unsafe extern "C" {
        fn xp_ko_store_read(ctx: *mut c_void, field: u32) -> Value;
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
                crate::sync::ACCOUNT.options[index as usize]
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
    unsafe extern "C" fn encode(raw: *mut c_void, plain: Span) -> Span {
        let out = &mut *raw.cast::<Vec<u8>>();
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
    unsafe extern "C" fn unused(_: *mut c_void, _: u32, _: Value) {}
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
                let model = Model {
                    ctx: ptr::from_mut(&mut encoded).cast(),
                    get: xp_ko_store_read,
                    set: unused,
                };
                xp_sync_store_save(json, &model, encode);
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
