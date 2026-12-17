//! Synchronous settings saves from Rust owners. Native entry points still use toJson.
use super::{
    ble, cbytes, raw_path, wire, xp_settings_tail, JsonOps, JsonWrite, PersistOps, Settings,
};
use core::{ffi::c_char, mem::MaybeUninit, ptr};

#[repr(C)]
struct Value {
    key: *const c_char,
    offset: u16,
    text: bool,
}

#[repr(C)]
struct Storage {
    begin: unsafe extern "C" fn(*mut usize, *mut wire::OutputSink, *mut PersistOps),
    fields: unsafe extern "C" fn(
        *mut Value,
        usize,
        *mut Settings,
        *mut *const u8,
        *mut *const crate::ble::Config,
    ) -> usize,
    end: unsafe extern "C" fn(*mut usize, bool),
}
extern "C" {
    static XP_SETTINGS_STORAGE: Storage;
}

// The native list supplies stable keys and offsets into the locked singleton.
// Only the initialized prefix is read. Never publish a truncated schema.
#[inline(never)]
unsafe fn emit(json: &JsonOps) -> bool {
    let mut fields = [const { MaybeUninit::<Value>::uninit() }; 96];
    let mut settings = MaybeUninit::uninit();
    let mut base = ptr::null();
    let mut config = ptr::null();
    let count = (XP_SETTINGS_STORAGE.fields)(
        fields.as_mut_ptr().cast(),
        fields.len(),
        settings.as_mut_ptr(),
        &mut base,
        &mut config,
    );
    let Some(fields) = fields.get(..count) else {
        return false;
    };
    let s = settings.assume_init_ref();
    let mut family_written = false;
    for field in fields {
        let field = field.assume_init_ref();
        let value = base.add(field.offset.into());
        let path = raw_path(field.key);
        if ptr::eq(value, s.font_family) {
            family_written = true;
            json.root_put(c"fontFamily", JsonWrite::Number, 1);
        } else if field.text {
            (json.put)(json.ctx, &path, JsonWrite::String as u32, 0, cbytes(value));
        } else {
            json.put(&path, JsonWrite::Number, (*value).into());
        }
    }
    xp_settings_tail(s, json, true, family_written);
    ble::xp_store_ble_write(&*config, json);
    true
}

// Keep the save buffers off the xp_app_loop stack on unrelated sleep and dictionary paths.
#[inline(never)]
pub(crate) fn save() -> bool {
    // beginReaderSave constructs the lock and byte sink in place. All loans
    // expire at endReaderSave, including on a short append or failed write.
    unsafe {
        let io = &XP_SETTINGS_STORAGE;
        let mut storage = MaybeUninit::<[usize; 12]>::uninit();
        let p = storage.as_mut_ptr().cast();
        let mut sink = MaybeUninit::uninit();
        let mut file = MaybeUninit::uninit();
        (io.begin)(p, sink.as_mut_ptr(), file.as_mut_ptr());
        let mut out = MaybeUninit::uninit();
        let mut ops = MaybeUninit::uninit();
        let sink = sink.assume_init_ref();
        wire::xp_store_output(out.as_mut_ptr(), sink.ctx, sink.append, ops.as_mut_ptr());
        let json = ops.assume_init_ref();
        let complete = emit(json);
        let ok = file
            .assume_init_ref()
            .save(|| complete && wire::xp_store_output_finish(json));
        (io.end)(p, ok);
        ok
    }
}

#[repr(C)]
struct StateStorage {
    begin:
        unsafe extern "C" fn(*mut usize, *mut wire::OutputSink, *mut PersistOps, *mut super::State),
    end: unsafe extern "C" fn(*mut usize, bool),
}
extern "C" {
    static XP_STATE_STORAGE: StateStorage;
}

// Keep the locked save and its buffers off the rest of the sleep path.
#[inline(never)]
pub(crate) fn save_sleep_state() {
    // beginReaderSave checks the in-place owner's size and alignment. The
    // sink, file and field pointers are initialized and valid until end.
    unsafe {
        let io = &XP_STATE_STORAGE;
        let mut storage = MaybeUninit::<[usize; 12]>::uninit();
        let p = storage.as_mut_ptr().cast();
        let mut sink = MaybeUninit::uninit();
        let mut file = MaybeUninit::uninit();
        let mut state = MaybeUninit::uninit();
        (io.begin)(p, sink.as_mut_ptr(), file.as_mut_ptr(), state.as_mut_ptr());
        let mut out = MaybeUninit::uninit();
        let mut ops = MaybeUninit::uninit();
        let sink = sink.assume_init_ref();
        wire::xp_store_output(out.as_mut_ptr(), sink.ctx, sink.append, ops.as_mut_ptr());
        let json = ops.assume_init_ref();
        super::xp_store_state_save(state.as_ptr(), json);
        // As in writeDocToFile, mkdir precedes the closing JSON bytes.
        let ok = file
            .assume_init_ref()
            .save(|| wire::xp_store_output_finish(json));
        (io.end)(p, ok);
    }
}

#[cfg(feature = "app-test")]
#[no_mangle]
pub extern "C" fn xp_test_settings_save() -> bool {
    save()
}
