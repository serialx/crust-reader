//! The active HTTP writer stays borrowed for the call. Neither the SDK
//! client nor a sink can outlive it. Drop the argument owner before TLS.
use super::*;
use crate::http_transfer::{
    xp_wifi_guard_enter_retire_n7_s1_s2_w3b as enter,
    xp_wifi_guard_exit_retire_n7_s1_s2_w3b as exit,
};
use rpc::Header;

unsafe extern "C" {
    fn xp_web_tls_new() -> *mut c_void;
    fn xp_web_tls_delete(tls: *mut c_void);
    fn xp_web_tls_header(tls: *mut c_void, h: Header);
    fn xp_web_relay_prepare(tls: *mut c_void, url: Span, method: Span, body: Span);
    fn xp_web_relay_header(headers: *const c_void, index: usize) -> Header;
    fn xp_web_relay_stream(tls: *mut c_void, minor: u8, sink: *mut c_void, push: rpc::Push)
        -> bool;
    fn xp_web_fetch_prepare(tls: *mut c_void, field: u32, bytes: Span);
    fn xp_web_fetch_path(tls: *mut c_void, field: u32) -> Span;
    fn xp_web_fetch_directory(p: *mut c_void, path: Span);
    fn xp_web_fetch_run(
        tls: *mut c_void,
        offset: usize,
        method: *const c_char,
        body: Span,
        sink: *mut c_void,
        callbacks: *const fetch::Sink,
        resumable: bool,
    ) -> fetch::Result;
    #[cfg(not(crust_shipping))]
    fn xp_web_fetch_configure(
        p: *mut c_void,
        client: *mut c_void,
        agent: *const c_char,
        timeout: u32,
        same: bool,
    );
    #[cfg(not(crust_shipping))]
    fn xp_web_fetch_log(
        tls: *mut c_void,
        event: u32,
        n: usize,
        elapsed: u32,
        text: *const c_char,
        connected: bool,
    );

}

#[cfg(crust_shipping)]
impl Request<'_, '_> {
    pub(in crate::web) fn release_rpc(&mut self, arguments: bool) {
        self.visit(|c| c.release_rpc(arguments));
    }
}
#[cfg(not(crust_shipping))]
unsafe extern "C" fn release(p: *mut c_void, arguments: bool) {
    context(p).release_rpc(arguments);
}
impl Context<'_> {
    fn release_rpc(&mut self, arguments: bool) {
        let c = self;
        if let Channel::Http { request, .. } = &mut c.channel {
            if arguments {
                drop(request.take());
            }
        }
        c.scratch = Vec::new();
    }
}
#[cfg(not(crust_shipping))]
const RPC: rpc::Rpc = rpc::Rpc {
    #[cfg(not(crust_shipping))]
    files: &FILES,
    send: send_json,
    release,
};
#[inline(never)]
unsafe extern "C" fn suspend(p: *mut c_void, begin: bool) {
    let c = context(p);
    let Channel::Http { client, .. } = &mut c.channel else {
        return;
    };
    if begin {
        if client.suspend(c.app).is_err() {
            c.failed = true;
        }
    } else {
        let _ = client.resume();
    }
}
unsafe extern "C" fn fetch_suspend(p: *mut c_void, begin: bool) {
    let api = crate::app::web_services::web_http();
    if begin {
        suspend(p, true);
        context(p).power = Some(enter(api.radio, api.diagnostics));
    } else {
        if let Some(token) = context(p).power.take() {
            exit(token, api.radio, api.diagnostics);
        }
        suspend(p, false);
    }
}
unsafe extern "C" fn tls_header(p: *mut c_void, h: Header) {
    xp_web_tls_header(context(p).physical, h)
}
unsafe extern "C" fn relay_prepare(p: *mut c_void, url: Span, method: Span, body: Span) {
    xp_web_relay_prepare(context(p).physical, url, method, body)
}
#[inline(never)]
unsafe extern "C" fn relay_stream(
    p: *mut c_void,
    sink: *mut rpc::RelaySink,
    push: rpc::Push,
) -> bool {
    let api = crate::app::web_services::web_http();
    let token = enter(api.radio, api.diagnostics);
    let c = context(p);
    let done = xp_web_relay_stream(c.physical, c.minor, sink.cast(), push);
    exit(token, api.radio, api.diagnostics);
    done
}
#[inline(never)]
unsafe extern "C" fn write(p: *mut c_void, data: Span) -> bool {
    let c = context(p);
    if c.failed {
        return false;
    }
    c.failed = c
        .channel
        .write(data.bytes())
        .and_then(|_| c.channel.flush())
        .is_err();
    !c.failed
}
// The host oracle also accepts a caller-supplied table. The device has
// exactly one synchronous writer, so it needs no runtime dispatch.
#[cfg(crust_shipping)]
impl rpc::Relay {
    pub(in crate::web) fn request_header(&self) -> unsafe extern "C" fn(*mut c_void, Header) {
        tls_header
    }
    pub(in crate::web) unsafe fn prepare(
        &self,
        p: *mut c_void,
        url: Span,
        method: Span,
        body: Span,
    ) {
        relay_prepare(p, url, method, body)
    }
    pub(in crate::web) unsafe fn suspend(&self, p: *mut c_void, begin: bool) {
        suspend(p, begin)
    }
    pub(in crate::web) unsafe fn stream(&self, p: *mut c_void, sink: *mut rpc::RelaySink) -> bool {
        relay_stream(p, sink, rpc::relay_push)
    }
    pub(in crate::web) unsafe fn header(&self, h: *const c_void, index: usize) -> Header {
        xp_web_relay_header(h, index)
    }
    pub(in crate::web) unsafe fn write(&self, p: *mut c_void, bytes: Span) -> bool {
        write(p, bytes)
    }
}
#[cfg(crust_shipping)]
const RELAY: rpc::Relay = rpc::Relay;
#[cfg(not(crust_shipping))]
const RELAY: rpc::Relay = rpc::Relay {
    request: &RPC,
    prepare: relay_prepare,
    suspend,
    request_tls: relay_stream,
    header: xp_web_relay_header,
    request_header: tls_header,
    write,
};
#[cfg(not(crust_shipping))]
unsafe extern "C" fn fetch_prepare(p: *mut c_void, field: u32, bytes: Span) {
    xp_web_fetch_prepare(context(p).physical, field, bytes)
}
#[cfg(not(crust_shipping))]
unsafe extern "C" fn path(p: *mut c_void, field: u32) -> Span {
    xp_web_fetch_path(context(p).physical, field)
}
#[cfg(not(crust_shipping))]
unsafe extern "C" fn run(
    p: *mut c_void,
    offset: usize,
    method: *const c_char,
    body: Span,
    sink: *mut c_void,
    callbacks: *const fetch::Sink,
) -> fetch::Result {
    let tls = context(p).physical;
    // SAFETY: fetch lends its NUL-terminated method through this synchronous call.
    let resumable = CStr::from_ptr(method) == c"GET" && body.len == 0;
    xp_web_fetch_run(tls, offset, method, body, sink, callbacks, resumable)
}
#[cfg(not(crust_shipping))]
unsafe extern "C" fn fetch_log(
    p: *mut c_void,
    event: u32,
    n: usize,
    elapsed: u32,
    text: *const c_char,
    connected: bool,
) {
    xp_web_fetch_log(context(p).physical, event, n, elapsed, text, connected)
}
#[cfg(crust_shipping)]
impl fetch::Fetch {
    pub(in crate::web) fn request_header(&self) -> unsafe extern "C" fn(*mut c_void, Header) {
        tls_header
    }
    pub(in crate::web) unsafe fn prepare(&self, p: *mut c_void, field: u32, bytes: Span) {
        xp_web_fetch_prepare(context(p).physical, field, bytes)
    }
    pub(in crate::web) unsafe fn path(&self, p: *mut c_void, field: u32) -> Span {
        xp_web_fetch_path(context(p).physical, field)
    }
    pub(in crate::web) unsafe fn directory(&self, p: *mut c_void, name: Span) {
        xp_web_fetch_directory(p, name)
    }
    pub(in crate::web) unsafe fn suspend(&self, p: *mut c_void, begin: bool) {
        fetch_suspend(p, begin)
    }
    pub(in crate::web) unsafe fn time(&self, _: *mut c_void) -> u32 {
        ticks()
    }
    pub(in crate::web) unsafe fn run(
        &self,
        p: *mut c_void,
        offset: usize,
        method: &CStr,
        body: &[u8],
        sink: *mut c_void,
    ) -> fetch::Result {
        let resumable = method == c"GET" && body.is_empty();
        xp_web_fetch_run(
            context(p).physical,
            offset,
            method.as_ptr(),
            Span::new(body),
            sink,
            &fetch::SINK,
            resumable,
        )
    }
}
#[cfg(crust_shipping)]
const FETCH: fetch::Fetch = fetch::Fetch;
#[cfg(not(crust_shipping))]
const FETCH: fetch::Fetch = fetch::Fetch {
    request: &RPC,
    prepare: fetch_prepare,
    request_header: tls_header,
    path,
    directory: xp_web_fetch_directory,
    suspend: fetch_suspend,
    run,
    configure: xp_web_fetch_configure,
    time,
    diagnostic: Some(fetch_log),
};
impl Context<'_> {
    pub(super) unsafe fn relay(&mut self) -> Result<()> {
        self.physical = xp_web_tls_new();
        if self.physical.is_null() {
            return Err(());
        }
        rpc::relay(
            self.entry(),
            #[cfg(not(crust_shipping))]
            &RPC,
            &RELAY,
        );
        xp_web_tls_delete(self.physical);
        self.physical = ptr::null_mut();
        Ok(())
    }
    pub(super) unsafe fn fetch(&mut self) -> Result<()> {
        self.physical = xp_web_tls_new();
        if self.physical.is_null() {
            return Err(());
        }
        fetch::fetch(
            self.entry(),
            #[cfg(not(crust_shipping))]
            &RPC,
            &FETCH,
        );
        xp_web_tls_delete(self.physical);
        self.physical = ptr::null_mut();
        Ok(())
    }
    pub(super) unsafe fn crypto(&mut self) -> Result<()> {
        // The request and the SDK owner stay live across the synchronous handler.
        rpc::crypto(
            self.entry(),
            #[cfg(not(crust_shipping))]
            &RPC,
        )
    }
}
