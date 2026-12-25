//! Synchronous settings saves from Rust owners. Native entry points use toJson.
use super::{table, wire, PersistOps};
use core::mem::MaybeUninit;

#[repr(C)]
struct Storage {
    begin: unsafe extern "C" fn(*mut usize, *mut wire::OutputSink, *mut PersistOps),
    end: unsafe extern "C" fn(*mut usize, bool),
}
extern "C" {
    static XP_SETTINGS_STORAGE: Storage;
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
        table::write(json);
        let ok = file
            .assume_init_ref()
            .save(|| wire::xp_store_output_finish(json));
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
