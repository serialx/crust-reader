// SAFETY(unsafe_code): Host-only C++ probes lend their strings and records until each synchronous comparison returns.
extern crate alloc;
use super::{history, protocol, Ptr, Span};
use crate::app::{
    abi::Text,
    session_log::{encode_line, Line},
};
use core::{ffi::c_void, mem::MaybeUninit};
use xp_core::sync::json::Model;
#[path = "legacy/protocol.rs"]
mod legacy;
use legacy::Transport;
#[repr(C)]
pub(in crate::app) struct Loan {
    pub(super) path: Span,
    pub(super) hash: Span,
    pub(super) document: *const c_void,
    pub(super) record: Ptr,
}
struct Legacy(Ptr);
impl protocol::Receive for Legacy {
    fn receive(&mut self, out: &protocol::Output) {
        unsafe { xp_ko_receive(self.0, out) }
    }
}
unsafe extern "C" {
    fn xp_ko_document(document: *const c_void) -> Span;
    fn xp_ko_input(record: Ptr, input: *mut protocol::Input);
    fn xp_ko_receive(record: Ptr, value: &protocol::Output);
}
/// # Safety
/// Descriptors and callbacks remain live for the synchronous request. No callback
/// may retain borrowed spans. Only defined model fields are requested by Rust.
#[no_mangle]
pub unsafe extern "C" fn xp_sync_request(method: u32, m: *const Model, t: *const Transport) -> u32 {
    legacy::run(method, &*m, &*t)
}

#[no_mangle]
pub unsafe extern "C" fn xp_ko_test_progress(
    document: *const c_void,
    record: Ptr,
    put: bool,
    start: Option<extern "C" fn()>,
) -> u32 {
    if let Some(start) = start {
        return owned_exchange(xp_ko_document(document), xp_ko_document(record), put, start);
    }
    // SAFETY: same native record contract as the reader loan.
    if put {
        let mut input = MaybeUninit::uninit();
        xp_ko_input(record, input.as_mut_ptr());
        protocol::execute(protocol::Request::Put(input.assume_init_ref()))
    } else {
        protocol::execute(protocol::Request::Get(
            super::bytes(xp_ko_document(document)),
            &mut Legacy(record),
        ))
    }
}
#[repr(C)]
struct Client {
    open: unsafe extern "C" fn(Ptr, *const c_void, Ptr, bool, *mut Model, *mut Transport),
    close: unsafe extern "C" fn(Ptr),
}
#[inline(never)]
unsafe fn with_client(client: &Client, loan: &Loan, put: bool) -> u32 {
    #[repr(C, align(16))]
    struct SessionSlot([MaybeUninit<usize>; 144]);
    let mut slot = SessionSlot([MaybeUninit::uninit(); 144]);
    let raw = slot.0.as_mut_ptr().cast();
    let mut model = MaybeUninit::uninit();
    let mut transport = MaybeUninit::uninit();
    (client.open)(
        raw,
        loan.document,
        loan.record,
        put,
        model.as_mut_ptr(),
        transport.as_mut_ptr(),
    );
    let result = legacy::run(
        if put { 3 } else { 2 },
        model.assume_init_ref(),
        transport.assume_init_ref(),
    );
    (client.close)(raw);
    result
}
#[no_mangle]
unsafe extern "C" fn xp_test_sync_progress(client: &Client, loan: &Loan, put: bool) -> u32 {
    with_client(client, loan, put)
}
#[no_mangle]
unsafe extern "C" fn xp_test_history_append(
    doc: Text,
    path: Text,
    title: Text,
    start: i64,
    chip: bool,
    seconds: u32,
    from: u16,
    to: u16,
) -> bool {
    // SAFETY: the fixture holds all three strings until append returns.
    unsafe {
        history::append(
            doc.bytes().unwrap_or_default(),
            path.bytes().unwrap_or_default(),
            title.bytes().unwrap_or_default(),
            start,
            chip,
            seconds,
            from,
            to,
        )
    }
}
#[no_mangle]
unsafe extern "C" fn xp_test_history_clock(chip: *mut bool) -> i64 {
    let (now, rtc) = history::clock();
    // SAFETY: optional fixture output is writable for this call.
    if let Some(out) = unsafe { chip.as_mut() } {
        *out = rtc;
    }
    now
}
#[no_mangle]
pub unsafe extern "C" fn xp_session_encode(
    out: *mut u8,
    size: usize,
    line: &Line,
    path: Text,
    title: Text,
    from: u16,
    to: u16,
) -> usize {
    // SAFETY: the frozen native writer lends disjoint initialized inputs and writable output.
    unsafe {
        encode_line(
            core::slice::from_raw_parts_mut(out, size),
            line,
            path.bytes().unwrap_or_default(),
            title.bytes().unwrap_or_default(),
            from,
            to,
        )
    }
}

mod bookmarks {
    use crate::app::{abi::Text as Span, bookmark_sync::edit, bookmarks::decode, resources::Text};
    use core::ffi::c_void;
    #[repr(C)]
    pub struct Ports {
        ctx: *mut c_void,
        save: unsafe extern "C" fn(*mut c_void, Span) -> bool,
    }

    #[no_mangle]
    pub unsafe extern "C" fn xp_bookmark_edit(
        ports: &Ports,
        previous: Span,
        current: Span,
    ) -> bool {
        let Ok(rows) = decode::<Text>(current.bytes().unwrap_or_default()) else {
            return false;
        };
        let Ok(update) = edit(previous.bytes().unwrap_or_default(), &rows) else {
            return false;
        };
        (ports.save)(ports.ctx, Span::from_bytes(&update.bytes))
    }
}

// Exercise the production owners separately from the legacy ABI adapter.
// The start hook excludes construction of the caller's existing PUT fields.
unsafe fn owned_exchange(document: Span, path: Span, put: bool, start: extern "C" fn()) -> u32 {
    let hash = super::bytes(document);
    if put {
        let mut local = super::progress::Local::default();
        local.document(hash);
        local.write(super::bytes(path), 0.0, None, false);
        start();
        return local.send();
    }
    let mut pull = super::progress::Pull::default();
    start();
    let result = pull.fetch(hash);
    if result == 0 {
        assert!(pull.progress.bytes() == b"/body/DocFragment[3]/body/p[9]");
        assert!(pull
            .position
            .as_ref()
            .is_some_and(|p| p.pages == 1 && p.paragraph == 3));
        assert!(pull.percentage == 0.25);
    }
    result
}
