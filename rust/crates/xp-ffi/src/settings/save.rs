//! Synchronous settings saves from Rust owners. Native entry points use toJson.
use super::{table, wire, PersistOps};
use core::mem::MaybeUninit;

unsafe extern "C" {
    fn xp_settings_save_begin(
        p: *mut usize,
        sink: *mut wire::OutputSink,
        file: *mut PersistOps,
    ) -> wire::Span;
    fn xp_settings_save_end(p: *mut usize, ok: bool);
    fn xp_state_save_end(p: *mut usize, ok: bool);
}

// Keep the save buffers off the xp_app_loop stack on unrelated sleep and dictionary paths.
#[inline(never)]
pub(crate) fn save() -> bool {
    // SAFETY: beginReaderSave constructs the lock and byte sink in place. All loans
    // expire at endReaderSave, including on a short append or failed write.
    let mut storage = MaybeUninit::<[usize; 12]>::uninit();
    let p = storage.as_mut_ptr().cast();
    let mut sink = MaybeUninit::uninit();
    let mut file = MaybeUninit::uninit();
    let mut out = MaybeUninit::uninit();
    let mut ops = MaybeUninit::uninit();
    unsafe {
        let span = xp_settings_save_begin(p, sink.as_mut_ptr(), file.as_mut_ptr());
        let sink = sink.assume_init_ref();
        wire::xp_store_output(out.as_mut_ptr(), sink.ctx, sink.append, ops.as_mut_ptr());
        let json = ops.assume_init_ref();
        table::write(json, span);
        let ok = file
            .assume_init_ref()
            .save(|| wire::xp_store_output_finish(json));
        xp_settings_save_end(p, ok);
        ok
    }
}

// Keep the locked save and its buffers off the rest of the sleep path.
#[inline(never)]
pub(crate) fn save_sleep_state() -> bool {
    save_state::<false>(|| {})
}

#[inline(always)]
pub(crate) fn save_state<const READER: bool>(failed: impl FnOnce()) -> bool {
    let mut storage = MaybeUninit::<[usize; 12]>::uninit();
    let slot = storage.as_mut_ptr().cast();
    let mut sink = MaybeUninit::uninit();
    let mut file = MaybeUninit::uninit();
    let mut out = MaybeUninit::uninit();
    let mut ops = MaybeUninit::uninit();
    // SAFETY: begin constructs the native lock and document in this slot.
    // The reader logs a failure before unlocking. Boot and sleep log at end.
    unsafe {
        let p = super::xp_state_save_begin(slot, sink.as_mut_ptr(), file.as_mut_ptr());
        let sink = sink.assume_init_ref();
        wire::xp_store_output(out.as_mut_ptr(), sink.ctx, sink.append, ops.as_mut_ptr());
        let json = ops.assume_init_ref();
        super::State::write(p, json);
        let file = file.assume_init_ref();
        // Reader close finishes before mkdir. Boot and sleep finish after it.
        let finish = || wire::xp_store_output_finish(json);
        let ok = if READER {
            let finished = finish();
            file.save(|| finished)
        } else {
            file.save(finish)
        };
        if !ok {
            failed();
        }
        xp_state_save_end(slot, READER || ok);
        ok
    }
}

#[cfg(feature = "app-test")]
#[no_mangle]
pub extern "C" fn xp_test_settings_save() -> bool {
    save()
}
