// SAFETY(unsafe_code): Only the release C++ fixture supplies this synchronous transport and its scratch.
use super::Vec;
use super::{c_void, Text};
use core::ptr::NonNull;

#[repr(C)]
struct Slot {
    _private: [u8; 0],
}

// These methods can only be called on the private, live slot lent by the fixture.
#[repr(C)]
pub(in crate::app) struct Transport {
    open: extern "C" fn(&mut Slot, &mut Text) -> *mut u8,
    probe: extern "C" fn(&mut Slot, Text, bool) -> Text,
    text: extern "C" fn(&mut Slot, usize) -> *mut u8,
    put: extern "C" fn(&mut Slot, usize) -> Text,
    page: extern "C" fn(&mut Slot, u64) -> Text,
    incompatible: extern "C" fn(),
    close: extern "C" fn(&mut Slot),
}

pub(super) struct Transfer<'a> {
    transport: &'a Transport,
    slot: &'a mut Slot,
    buffer: NonNull<u8>,
}
pub(super) unsafe fn sync(context: *mut c_void, transport: &Transport) -> bool {
    // SAFETY: the release open function constructed a slot in this reader-owned memory.
    let slot = unsafe { &mut *context.cast::<Slot>() };
    let mut server = Text::from_bytes(b"");
    let buffer = NonNull::new((transport.open)(slot, &mut server));
    let ok = buffer.is_some_and(|buffer| {
        // SAFETY: the caller lends the configured server through the probe.
        unsafe { server.bytes() }.is_some_and(|url| {
            Transfer {
                transport,
                slot,
                buffer,
            }
            .run(url)
        })
    });
    (transport.close)(slot);
    ok
}
impl Transfer<'_> {
    pub(super) fn buffers<'a>(
        &'a mut self,
        _short: &'a mut [u8; 15],
        _owned: &'a mut Vec<u8>,
        n: usize,
    ) -> Option<(&'a mut [u8], &'a mut [u8])> {
        let p = NonNull::new((self.transport.text)(self.slot, n))?;
        // SAFETY: the release callback resizes a separate string until the next upload.
        let text = unsafe { core::slice::from_raw_parts_mut(p.as_ptr(), n) };
        Some((self.output(), text))
    }

    pub(super) fn output(&mut self) -> &mut [u8] {
        // SAFETY: the release buffer is 32768 bytes, including its trailing NUL.
        unsafe { core::slice::from_raw_parts_mut(self.buffer.as_ptr(), 32767) }
    }
    fn response(&self, text: Text) -> &[u8] {
        // SAFETY: response data lives in the slot until the next exclusive request.
        unsafe { text.bytes() }.unwrap_or_default()
    }
    pub(super) fn probe(&mut self, base: &[u8], http: bool) -> &[u8] {
        let text = (self.transport.probe)(self.slot, Text::from_bytes(base), http);
        self.response(text)
    }
    pub(super) fn put_request(&mut self, n: usize) -> &[u8] {
        let text = (self.transport.put)(self.slot, n);
        self.response(text)
    }
    pub(super) fn page(&mut self, cursor: u64) -> &[u8] {
        let text = (self.transport.page)(self.slot, cursor);
        self.response(text)
    }
    pub(super) fn incompatible(&self) {
        (self.transport.incompatible)()
    }
}

pub(in crate::app) unsafe fn run(path: Text, hash: &[u8]) -> bool {
    extern "C" {
        fn xp_test_clipping_open(slot: *mut c_void, hash: Text) -> *const Transport;
        fn xp_test_clipping_close(slot: *mut c_void);
    }
    let mut storage = core::mem::MaybeUninit::<[usize; 32]>::uninit();
    let slot = storage.as_mut_ptr().cast();
    let transport = xp_test_clipping_open(slot, Text::from_bytes(hash));
    let ok = super::xp_sync_clippings(path, slot, &*transport);
    xp_test_clipping_close(slot);
    ok
}
