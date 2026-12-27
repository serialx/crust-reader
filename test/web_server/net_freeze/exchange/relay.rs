// SAFETY(unsafe_code): The host oracle lends its service table, client and callbacks through the synchronous relay.
use super::*;
#[repr(C)]
pub struct Relay {
    pub(in crate::web) request: *const Rpc,
    pub(in crate::web) prepare: unsafe extern "C" fn(*mut c_void, Span, Span, Span),
    pub(in crate::web) suspend: unsafe extern "C" fn(*mut c_void, bool),
    pub(in crate::web) request_tls: unsafe extern "C" fn(*mut c_void, *mut RelaySink, Push) -> bool,
    pub(in crate::web) header: unsafe extern "C" fn(*const c_void, usize) -> Header,
    pub(in crate::web) request_header: unsafe extern "C" fn(*mut c_void, Header),
    pub(in crate::web) write: unsafe extern "C" fn(*mut c_void, Span) -> bool,
}

impl Relay {
    pub(super) fn request_header(&self) -> unsafe extern "C" fn(*mut c_void, Header) {
        self.request_header
    }
    pub(super) unsafe fn prepare(&self, p: *mut c_void, url: Span, method: Span, body: Span) {
        (self.prepare)(p, url, method, body)
    }
    pub(super) unsafe fn suspend(&self, p: *mut c_void, begin: bool) {
        (self.suspend)(p, begin)
    }
    pub(super) unsafe fn stream(&self, p: *mut c_void, sink: *mut RelaySink) -> bool {
        (self.request_tls)(p, sink, relay_push)
    }
    pub(super) unsafe fn header(&self, h: *const c_void, index: usize) -> Header {
        (self.header)(h, index)
    }
    pub(super) unsafe fn write(&self, p: *mut c_void, bytes: Span) -> bool {
        (self.write)(p, bytes)
    }
}

/// # Safety
/// The host supplies the live descriptor and context for this call only.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn xp_web_relay(ctx: *mut c_void, services: *const Relay) {
    if let Some(s) = services.as_ref() {
        if let Some(request) = s.request.as_ref() {
            relay(ctx, request, s);
        }
    }
}
