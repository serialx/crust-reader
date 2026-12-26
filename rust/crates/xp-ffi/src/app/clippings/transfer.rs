//! The manual and sleep sync jobs share this synchronous transaction.
//! No clipping service lease crosses a network call.
use super::super::clippings_wire::{
    xp_clipping_json_ack, xp_clipping_json_page, xp_clipping_json_upload,
};
use super::{
    abi::Text, metadata, xp_clippings_p18_copy_row, xp_clippings_p18_count,
    xp_clippings_p18_finish_deletions, xp_clippings_p18_finish_uploads, xp_clippings_p18_load,
    xp_clippings_p18_next_deletion, xp_clippings_p18_prepare_sync, xp_clippings_p18_read_text,
    xp_clippings_p18_unload, Record,
};
use core::ffi::c_void;

#[cfg(any(not(feature = "app-test"), feature = "clipping-test"))]
#[path = "client.rs"]
mod client;
#[cfg(any(not(feature = "app-test"), feature = "clipping-test"))]
use client::Transfer;
#[cfg(any(not(feature = "app-test"), feature = "clipping-test"))]
pub(in crate::app) use client::Transport;
// The frozen host client and reader mocks use the release callback ABI.
#[cfg(all(feature = "app-test", not(feature = "clipping-test")))]
#[repr(C)]
pub(in crate::app) struct Transport {
    open: unsafe extern "C" fn(*mut c_void, *mut Text) -> *mut u8,
    probe: unsafe extern "C" fn(*mut c_void, Text, bool) -> Text,
    text: unsafe extern "C" fn(*mut c_void, usize) -> *mut u8,
    put: unsafe extern "C" fn(*mut c_void, usize) -> Text,
    page: unsafe extern "C" fn(*mut c_void, u64) -> Text,
    incompatible: unsafe extern "C" fn(),
    close: unsafe extern "C" fn(*mut c_void),
}

#[cfg(all(feature = "app-test", not(feature = "clipping-test")))]
struct Transfer<'a> {
    transport: &'a Transport,
    context: *mut c_void,
    buffer: *mut u8,
}

#[cfg(all(feature = "app-test", not(feature = "clipping-test")))]
impl Transfer<'_> {
    fn put_request(&mut self, size: usize) -> Text {
        // SAFETY: the release host fixture owns the context and buffer through close.
        unsafe { (self.transport.put)(self.context, size) }
    }
    fn probe(&mut self, base: &[u8], http: bool) -> Text {
        // SAFETY: the release host fixture owns the context and buffer through close.
        unsafe { (self.transport.probe)(self.context, Text::from_bytes(base), http) }
    }
    fn page(&mut self, cursor: u64) -> Text {
        // SAFETY: the release host fixture owns the context and buffer through close.
        unsafe { (self.transport.page)(self.context, cursor) }
    }
    fn text(&mut self, n: usize) -> *mut u8 {
        // SAFETY: the release host fixture owns the context and buffer through close.
        unsafe { (self.transport.text)(self.context, n) }
    }
    fn incompatible(&self) {
        // SAFETY: the release host fixture owns the context and buffer through close.
        unsafe { (self.transport.incompatible)() }
    }
}
impl Transfer<'_> {
    fn put(&mut self, row: &Record, text: Text, deleted: bool) -> bool {
        // The request and response share 32 KiB. Leave room for the HTTP terminator.
        unsafe {
            let size = xp_clipping_json_upload(self.buffer, 32 * 1024 - 1, row, text, deleted);
            size != 0 && xp_clipping_json_ack(self.put_request(size), true)
        }
    }

    // Commit each batch only after all its acknowledgements. A retry replays
    // the entire unfinished batch, including any already accepted prefix.
    #[inline(never)]
    fn upload(&mut self) -> bool {
        let mut offset = 0;
        let mut row = Record::default();
        loop {
            if unsafe { xp_clippings_p18_next_deletion(&mut offset, &mut row.id) } == 0 {
                return false;
            }
            if row.id[0] == 0 {
                break;
            }
            if !self.put(&row, Text::from_bytes(b""), true) {
                return false;
            }
        }
        if xp_clippings_p18_finish_deletions() == 0 {
            return false;
        }

        let mut index = 0;
        while index < xp_clippings_p18_count() {
            if unsafe { xp_clippings_p18_copy_row(index, &mut row) } == 0 {
                return false;
            }
            if row.pending != 0 {
                // Size the native string from a fresh metadata read, as for readClippingText.
                let Some(Some(length)) = metadata(|s| s.row(index as usize).map(|r| r.text_length))
                else {
                    return false;
                };
                let mut short = [0; 15];
                let text = if usize::from(length) <= short.len() {
                    short.as_mut_ptr()
                } else {
                    self.text(length.into())
                };
                if text.is_null() {
                    return false;
                }
                let mut used = 0;
                if unsafe { xp_clippings_p18_read_text(index, text, length.into(), &mut used) } == 0
                {
                    return false;
                }
                let quote = Text {
                    data: text,
                    len: used as usize,
                };
                if !self.put(&row, quote, false) {
                    return false;
                }
            }
            index += 1;
        }
        true
    }

    fn run(&mut self, server: Text) -> bool {
        let Some(server) = (unsafe { server.bytes() }) else {
            return false;
        };
        let (base, http) = xp_core::sync::credentials::base_url(server);
        let response = self.probe(base, http);
        if !unsafe { xp_clipping_json_ack(response, false) } {
            self.incompatible();
            return false;
        }
        if xp_clippings_p18_prepare_sync() == 0
            || !self.upload()
            || xp_clippings_p18_finish_uploads() == 0
        {
            return false;
        }

        let mut cursor = 0;
        let mut more = true;
        while more {
            let page = self.page(cursor);
            if !unsafe { xp_clipping_json_page(page, &mut cursor, &mut more) } {
                return false;
            }
        }
        true
    }
}

/// The caller lends the path and a live, exclusive transport context until return.
/// Callbacks cannot reenter. open lends the configured URL through probe and 32 KiB
/// until close. The text buffer lasts until resized or closed. Responses expire
/// at the next request.
#[no_mangle]
pub(in crate::app) unsafe extern "C" fn xp_sync_clippings(
    path: Text,
    context: *mut c_void,
    transport: &Transport,
) -> bool {
    let empty = Text::from_bytes(b"");
    if context.is_null()
        || unsafe { xp_clippings_p18_load(path, empty, empty, Text::from_bytes(b"epub")) } == 0
    {
        return false;
    }
    #[cfg(all(feature = "app-test", not(feature = "clipping-test")))]
    let ok = {
        let mut server = empty;
        // SAFETY: the caller lends an exclusive, initialized host context.
        let buffer = unsafe { (transport.open)(context, &mut server) };
        let ok = !buffer.is_null()
            && Transfer {
                transport,
                context,
                buffer,
            }
            .run(server);
        // SAFETY: the same host context is closed once after every open attempt.
        unsafe { (transport.close)(context) };
        ok
    };
    #[cfg(any(not(feature = "app-test"), feature = "clipping-test"))]
    // SAFETY: reader open constructed this exclusive slot and lends the hash until close.
    let ok = unsafe { client::sync(context, transport) };
    xp_clippings_p18_unload();
    ok
}
