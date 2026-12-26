// SAFETY(unsafe_code): The SDK owns the HTTP session, credential headers and scratch buffer.
//! The reader lends the document hash and a slot for the SDK client.
//! The request buffer must be returned before unloading the book.
use super::Vec;
use super::{c_void, Text};
use core::ffi::{c_char, CStr};
use core::ptr::NonNull;

#[repr(C)]
pub(in crate::app) struct Transport {
    hash: Text,
}
#[repr(C)]
struct Slot {
    _private: [u8; 0],
}
unsafe extern "C" {
    fn xp_clip_open(slot: &mut Slot, server: &mut Text) -> *mut u8;
    safe fn xp_clip_close(slot: &mut Slot);
    fn xp_clip_url(slot: &mut Slot, parts: *const Text, n: usize);
    fn xp_clip_begin(slot: &mut Slot, suffix: Text) -> bool;
    safe fn xp_clip_headers() -> usize;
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
    buffer: NonNull<u8>,
}

impl Drop for Transfer<'_> {
    fn drop(&mut self) {
        // SAFETY: each emplaced resource set is reset exactly once, even on open failure.
        xp_clip_close(self.slot)
    }
}

pub(super) unsafe fn sync(context: *mut c_void, document: &Transport) -> bool {
    // SAFETY: the native open constructs this exclusive slot in place.
    let slot = unsafe { &mut *context.cast::<Slot>() };
    let mut server = Text::from_bytes(b"");
    // SAFETY: the server borrows the active credential store until return.
    let buffer = unsafe { xp_clip_open(slot, &mut server) };
    let Some(buffer) = NonNull::new(buffer) else {
        // SAFETY: open emplaces resources even on failure.
        xp_clip_close(slot);
        return false;
    };
    let mut transfer = Transfer {
        slot,
        hash: document.hash,
        buffer,
    };
    // SAFETY: the store lends the server name through the probe.
    unsafe { server.bytes() }.is_some_and(|server| transfer.run(server))
}

fn error(message: &CStr) {
    // SAFETY: the SDK logger consumes the C string synchronously.
    unsafe { xp_clip_log(message.as_ptr(), 0, false) }
}

impl Transfer<'_> {
    pub(super) fn buffers<'a>(
        &'a mut self,
        short: &'a mut [u8; 15],
        owned: &'a mut Vec<u8>,
        n: usize,
    ) -> Option<(&'a mut [u8], &'a mut [u8])> {
        if n <= short.len() {
            return Some((self.output(), short.get_mut(..n)?));
        }
        owned.clear();
        // The release string starts with 15 inline bytes and doubles on growth.
        let capacity = owned.capacity().saturating_sub(1).max(short.len());
        if n > capacity {
            // Keep the old allocation live until its replacement, including the
            // trailing byte in the original string allocation, has succeeded.
            let mut replacement = Vec::new();
            replacement
                .try_reserve_exact(n.max(capacity * 2) + 1)
                .ok()?;
            *owned = replacement;
        }
        owned.resize(n, 0);
        Some((self.output(), owned))
    }

    pub(super) fn output(&mut self) -> &mut [u8] {
        // SAFETY: the SDK lends 32 KiB exclusively between requests. Leave room for NUL.
        unsafe { core::slice::from_raw_parts_mut(self.buffer.as_ptr(), 32 * 1024 - 1) }
    }

    pub(super) fn incompatible(&self) {
        error(c"Clipping sync requires a compatible crosspoint-sync server");
    }

    pub(super) fn probe(&mut self, base: &[u8], http: bool) -> &[u8] {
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

    pub(super) fn page(&mut self, mut cursor: u64) -> &[u8] {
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

    pub(super) fn put_request(&mut self, n: usize) -> &[u8] {
        self.request(b"", n)
    }

    fn request(&mut self, suffix: &[u8], payload: usize) -> &[u8] {
        let empty: &[u8] = &[];
        // SAFETY: the SDK copies the suffix before returning, without retaining Rust data.
        if !unsafe { xp_clip_begin(self.slot, Text::from_bytes(suffix)) } {
            error(c"Invalid sync URL");
            return empty;
        }
        let mut basic = true;
        // SAFETY: the credential store is stable throughout this synchronous loop.
        for i in 0..xp_clip_headers() {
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
        // SAFETY: the SDK initialized this prefix and left one byte for NUL.
        let response =
            unsafe { core::slice::from_raw_parts_mut(self.buffer.as_ptr(), received + 1) };
        response[received] = 0;
        &response[..received]
    }
}

#[inline(never)]
pub(in crate::app) fn run(path: Text, hash: &[u8]) -> bool {
    let mut slot = core::mem::MaybeUninit::<[usize; 16]>::uninit();
    let transport = Transport {
        hash: Text::from_bytes(hash),
    };
    // SAFETY: open constructs the bounded slot. Both strings live through close.
    unsafe { super::xp_sync_clippings(path, slot.as_mut_ptr().cast(), &transport) }
}
