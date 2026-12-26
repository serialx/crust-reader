//! The reader lends the document hash and a slot for the SDK client.
//! The request buffer must be returned before unloading the book.
extern crate alloc;
use super::{c_void, Text};
use alloc::vec::Vec;
use core::ffi::{c_char, CStr};

#[repr(C)]
pub(in crate::app) struct Transport {
    hash: Text,
}
#[repr(C)]
struct Slot {
    _private: [u8; 0],
}
extern "C" {
    fn xp_clip_open(slot: &mut Slot, server: &mut Text) -> *mut u8;
    fn xp_clip_close(slot: &mut Slot);
    fn xp_clip_url(slot: &mut Slot, parts: *const Text, n: usize);
    fn xp_clip_begin(slot: &mut Slot, suffix: Text) -> bool;
    fn xp_clip_headers() -> usize;
    fn xp_clip_custom(slot: &mut Slot, i: usize) -> Text;
    fn xp_clip_auth(slot: &mut Slot, basic: bool);
    fn xp_clip_send(
        slot: &mut Slot,
        method: *const c_char,
        payload: usize,
        received: &mut usize,
        complete: &mut bool,
    ) -> i32;
    fn xp_clip_log(message: *const c_char, status: i32, complete: bool);
}

pub(super) struct Transfer<'a> {
    slot: &'a mut Slot,
    hash: Text,
    pub(super) buffer: *mut u8,
    quote: Vec<u8>,
}

impl Drop for Transfer<'_> {
    fn drop(&mut self) {
        self.quote = Vec::new();
        // SAFETY: each emplaced resource set is reset exactly once, even on open failure.
        unsafe { xp_clip_close(self.slot) }
    }
}

pub(super) unsafe fn sync(context: *mut c_void, document: &Transport) -> bool {
    // SAFETY: the native caller constructed the slot and lends it until this function returns.
    let slot = unsafe { &mut *context.cast::<Slot>() };
    let mut server = Text::from_bytes(b"");
    // SAFETY: server is initialized by the reader while the slot is live.
    let buffer = unsafe { xp_clip_open(slot, &mut server) };
    let mut transfer = Transfer {
        slot,
        hash: document.hash,
        buffer,
        quote: Vec::new(),
    };
    !buffer.is_null() && transfer.run(server)
}

fn error(message: &CStr) {
    // SAFETY: the SDK logger consumes the C string synchronously.
    unsafe { xp_clip_log(message.as_ptr(), 0, false) }
}

impl Transfer<'_> {
    pub(super) fn text(&mut self, n: usize) -> *mut u8 {
        self.quote.clear();
        let capacity = self.quote.capacity().max(15);
        let reserve = if n > capacity { n.max(capacity * 2) } else { n };
        if self.quote.try_reserve_exact(reserve).is_err() {
            return core::ptr::null_mut();
        }
        self.quote.resize(n, 0);
        self.quote.as_mut_ptr()
    }

    pub(super) fn incompatible(&self) {
        error(c"Clipping sync requires a compatible crosspoint-sync server");
    }

    pub(super) fn probe(&mut self, base: &[u8], http: bool) -> Text {
        let parts = [
            Text::from_bytes(if http { b"http://" } else { b"" }),
            Text::from_bytes(base),
            Text::from_bytes(b"/api/v1/clippings/"),
            self.hash,
        ];
        // SAFETY: all parts are borrowed through the call, including the reader's document hash.
        unsafe { xp_clip_url(self.slot, parts.as_ptr(), parts.len()) };
        self.request(b"?cursor=0&limit=1&format=reader", 0)
    }

    pub(super) fn page(&mut self, mut cursor: u64) -> Text {
        const QUERY: &[u8] = b"?limit=1&format=reader&cursor=";
        let mut suffix = [0; QUERY.len() + 20];
        let mut i = suffix.len();
        loop {
            i -= 1;
            suffix[i] = b'0' + (cursor % 10) as u8;
            cursor /= 10;
            if cursor == 0 {
                break;
            }
        }
        let start = i - QUERY.len();
        suffix[start..i].copy_from_slice(QUERY);
        self.request(&suffix[start..], 0)
    }

    pub(super) fn put_request(&mut self, n: usize) -> Text {
        self.request(b"", n)
    }

    fn request(&mut self, suffix: &[u8], payload: usize) -> Text {
        let empty = Text::from_bytes(b"");
        // SAFETY: the SDK copies the suffix before returning, without retaining Rust data.
        if !unsafe { xp_clip_begin(self.slot, Text::from_bytes(suffix)) } {
            error(c"Invalid sync URL");
            return empty;
        }
        let mut basic = true;
        // SAFETY: the credential store is stable throughout this synchronous loop.
        for i in 0..unsafe { xp_clip_headers() } {
            // SAFETY: i is inside the same header collection. Only its name is borrowed.
            let name = unsafe { xp_clip_custom(self.slot, i).bytes() }.unwrap_or_default();
            let name = name.split(|&b| b == 0).next().unwrap_or_default();
            basic &= !name.eq_ignore_ascii_case(b"Authorization");
        }
        let method = if payload == 0 { c"GET" } else { c"PUT" };
        let mut received = 0;
        let mut complete = false;
        // SAFETY: the client consumes the upload before its bounded response sink overwrites it.
        let status = unsafe {
            xp_clip_auth(self.slot, basic);
            xp_clip_send(
                self.slot,
                method.as_ptr(),
                payload,
                &mut received,
                &mut complete,
            )
        };
        if status != 200 || !complete {
            // SAFETY: null selects the status log, which retains no arguments.
            unsafe { xp_clip_log(core::ptr::null(), status, complete) };
            return empty;
        }
        // SAFETY: the response sink always leaves one byte for the terminator.
        unsafe { self.buffer.add(received).write(0) };
        Text {
            data: self.buffer,
            len: received,
        }
    }
}
