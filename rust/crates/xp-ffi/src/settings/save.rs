//! Synchronous settings saves from Rust owners. Native entry points use toJson.
use super::{table, wire, PersistOps};
use core::mem::MaybeUninit;

unsafe extern "C" {
    fn xp_settings_save_begin(p: *mut usize, sink: *mut wire::OutputSink, file: *mut PersistOps);
    fn xp_settings_save_end(p: *mut usize, ok: bool);
    fn xp_state_save_begin(
        p: *mut usize,
        sink: *mut wire::OutputSink,
        file: *mut PersistOps,
        state: *mut super::State,
    );
    fn xp_state_save_end(p: *mut usize, ok: bool);
}

// Keep the save buffers off the xp_app_loop stack on unrelated sleep and dictionary paths.
#[inline(never)]
pub(crate) fn save() -> bool {
    // SAFETY: beginReaderSave constructs the lock and byte sink in place. All loans
    // expire at endReaderSave, including on a short append or failed write.
    unsafe {
        let mut storage = MaybeUninit::<[usize; 12]>::uninit();
        let p = storage.as_mut_ptr().cast();
        let mut sink = MaybeUninit::uninit();
        let mut file = MaybeUninit::uninit();
        xp_settings_save_begin(p, sink.as_mut_ptr(), file.as_mut_ptr());
        let mut out = MaybeUninit::uninit();
        let mut ops = MaybeUninit::uninit();
        let sink = sink.assume_init_ref();
        wire::xp_store_output(out.as_mut_ptr(), sink.ctx, sink.append, ops.as_mut_ptr());
        let json = ops.assume_init_ref();
        table::write(json);
        let ok = file
            .assume_init_ref()
            .save(|| wire::xp_store_output_finish(json));
        xp_settings_save_end(p, ok);
        ok
    }
}

// Keep the locked save and its buffers off the rest of the sleep path.
#[inline(never)]
pub(crate) fn save_sleep_state() {
    // SAFETY: beginReaderSave checks the in-place owner's size and alignment. The
    // sink, file and field pointers are initialized and valid until end.
    unsafe {
        let mut storage = MaybeUninit::<[usize; 12]>::uninit();
        let p = storage.as_mut_ptr().cast();
        let mut sink = MaybeUninit::uninit();
        let mut file = MaybeUninit::uninit();
        let mut state = MaybeUninit::uninit();
        xp_state_save_begin(p, sink.as_mut_ptr(), file.as_mut_ptr(), state.as_mut_ptr());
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
        xp_state_save_end(p, ok);
    }
}

#[cfg(feature = "app-test")]
#[no_mangle]
pub extern "C" fn xp_test_settings_save() -> bool {
    save()
}
