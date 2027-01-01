// SAFETY(unsafe_code): The mapping oracle supplies a borrowed book and mock upload, digest and release functions.
use super::super::{Metadata, Rich};
use super::*;
use core::mem::MaybeUninit;
use transfer::Transport;
pub(super) unsafe fn mapped(
    book: &ReaderBook,
    snapshot: &Snapshot,
    sink: &SleepSync,
    data: (&[u8], f32, Option<&Rich>, Option<&Span>, &[u8], &[u8]),
) {
    let (path, pct, rich, filename, title, author) = data;
    let xpath = Span::new(path);
    (sink.write)(
        xpath,
        pct,
        rich.map_or(ptr::null(), ptr::from_ref),
        filename.map_or(ptr::null(), ptr::from_ref),
        Span::new(title),
        Span::new(author),
    );
    if snapshot.metadata {
        if snapshot.extended {
            book.write_extended(|fields| Metadata::lend(fields, |m| (sink.extended)(m)))
        }
        if let Some(path) = exchange::sidecar_path(progress_mapping::span(snapshot.path)) {
            (sink.sidecar)(path.as_ptr().cast(), 2048)
        }
    }
}

#[repr(C)]
pub(super) struct SleepSync {
    lend_framebuffer: bool,
    stage: unsafe extern "C" fn(bool),
    options: unsafe extern "C" fn(*mut Snapshot),
    pub(super) write: unsafe extern "C" fn(Span, f32, *const Rich, *const Span, Span, Span),
    pub(super) extended: unsafe extern "C" fn(*const Metadata),
    pub(super) sidecar: unsafe extern "C" fn(*const core::ffi::c_char, usize),
    failed: unsafe extern "C" fn(),
    filename: unsafe extern "C" fn() -> bool,
    document: unsafe extern "C" fn(Ptr, Span, *mut exchange::oracle::Loan) -> Ptr,
    clippings: unsafe extern "C" fn() -> bool,
    clip_open: unsafe extern "C" fn(Ptr, *const c_void) -> *const Transport,
    clip_close: unsafe extern "C" fn(Ptr),
}

#[no_mangle]
unsafe extern "C" fn xp_test_sleep_map(
    book: &ReaderBook,
    sync: &SleepSync,
    snapshot: &Snapshot,
) -> bool {
    PendingSleep::map(book, snapshot, sync).is_some()
}

// The host supplies the network and digest doubles around the same snapshot,
// account checks and upload as firmware.
#[no_mangle]
unsafe extern "C" fn xp_test_sync_upload(
    path: Span,
    moved: Span,
    start: unsafe extern "C" fn(Ptr) -> bool,
    digest: unsafe extern "C" fn(Span, bool) -> Span,
    release: unsafe extern "C" fn(Ptr),
) {
    let path = progress_mapping::span(path);
    let mut pending = PendingSleep::new(path, Position::default(), 1);
    xp_sleep_sync_stage(pending.is_some());
    if moved.len > 0 {
        PendingSleep::moved(&mut pending, path, progress_mapping::span(moved));
    }
    let mut storage = MaybeUninit::<[u64; 92]>::uninit();
    let slot = storage.as_mut_ptr().cast();
    if start(slot) {
        let local = xp_sleep_sync_local().cast::<Local>();
        local.write(Local::default());
        (*local).write(b"/body", 0.5, None, true);
        let book = pending.take().unwrap();
        book.upload(|path, filename| {
            let hash = digest(Span::new(path.bytes()), filename);
            (hash.len != 0).then(|| progress_mapping::span(hash))
        });
        release(slot);
    }
}
