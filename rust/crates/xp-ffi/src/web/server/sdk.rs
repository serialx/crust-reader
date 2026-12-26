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
    fn xp_web_fetch_configure(
        p: *mut c_void,
        client: *mut c_void,
        agent: *const c_char,
        timeout: u32,
        same: bool,
    );
    #[cfg(not(target_os = "none"))]
    fn xp_web_fetch_log(
        tls: *mut c_void,
        event: u32,
        n: usize,
        elapsed: u32,
        text: *const c_char,
        connected: bool,
    );

    fn xp_web_crypto_new() -> *mut c_void;
    fn xp_web_crypto_delete(crypto: *mut c_void);
    fn xp_web_crypto_init(crypto: *mut c_void);
    fn xp_web_crypto_buffer(crypto: *mut c_void, index: u32, len: usize) -> *mut u8;
    fn xp_web_crypto_call(
        crypto: *mut c_void,
        op: u32,
        a: Span,
        b: Span,
        data: Span,
        out: *mut u8,
        capacity: usize,
    ) -> isize;
    fn xp_web_crypto_output(crypto: *mut c_void, index: u32) -> Span;
    fn xp_web_crypto_error(crypto: *mut c_void) -> Span;
    fn xp_web_crypto_password(crypto: *mut c_void, text: Span);
    fn xp_web_crypto_encode(crypto: *mut c_void, bytes: Span, out: *mut Span) -> bool;
    fn xp_web_crypto_clear(crypto: *mut c_void);
    #[cfg(not(target_os = "none"))]
    fn xp_web_crypto_oom(p: *mut c_void, operation: *const c_char);
}

unsafe extern "C" fn release(p: *mut c_void, arguments: bool) {
    let c = context(p);
    if let Channel::Http { request, .. } = &mut c.channel {
        if arguments {
            drop(request.take());
        }
    }
    c.scratch = Vec::new();
}
const RPC: rpc::Rpc = rpc::Rpc {
    files: &FILES,
    send: send_json,
    release,
};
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
const RELAY: rpc::Relay = rpc::Relay {
    request: &RPC,
    prepare: relay_prepare,
    suspend,
    request_tls: relay_stream,
    header: xp_web_relay_header,
    request_header: tls_header,
    write,
};
unsafe extern "C" fn fetch_prepare(p: *mut c_void, field: u32, bytes: Span) {
    xp_web_fetch_prepare(context(p).physical, field, bytes)
}
unsafe extern "C" fn path(p: *mut c_void, field: u32) -> Span {
    xp_web_fetch_path(context(p).physical, field)
}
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
#[cfg(not(target_os = "none"))]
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
    #[cfg(not(target_os = "none"))]
    diagnostic: Some(fetch_log),
};
unsafe extern "C" fn init(p: *mut c_void) {
    xp_web_crypto_init(context(p).physical)
}
unsafe extern "C" fn allocate(p: *mut c_void, index: u32, len: usize) -> *mut u8 {
    xp_web_crypto_buffer(context(p).physical, index, len)
}
unsafe extern "C" fn call(
    p: *mut c_void,
    op: u32,
    a: Span,
    b: Span,
    data: Span,
    out: *mut u8,
    capacity: usize,
) -> isize {
    xp_web_crypto_call(context(p).physical, op, a, b, data, out, capacity)
}
unsafe extern "C" fn output(p: *mut c_void, index: u32) -> Span {
    xp_web_crypto_output(context(p).physical, index)
}
unsafe extern "C" fn error(p: *mut c_void) -> Span {
    xp_web_crypto_error(context(p).physical)
}
unsafe extern "C" fn password(p: *mut c_void, text: Span) {
    xp_web_crypto_password(context(p).physical, text)
}
unsafe extern "C" fn encode(p: *mut c_void, bytes: Span, out: *mut Span) -> bool {
    xp_web_crypto_encode(context(p).physical, bytes, out)
}
unsafe extern "C" fn clear(p: *mut c_void) {
    xp_web_crypto_clear(context(p).physical)
}
const CRYPTO: rpc::Crypto = rpc::Crypto {
    request: &RPC,
    initialize: init,
    allocate,
    decode: device::xp_web_decode,
    call,
    output,
    last_error: error,
    password,
    encode,
    clear,
    #[cfg(not(target_os = "none"))]
    oom: xp_web_crypto_oom,
};

impl Context<'_> {
    pub(super) unsafe fn relay(&mut self) -> Result<()> {
        self.physical = xp_web_tls_new();
        if self.physical.is_null() {
            return Err(());
        }
        rpc::xp_web_relay(self.ptr(), &RELAY);
        xp_web_tls_delete(self.physical);
        self.physical = ptr::null_mut();
        Ok(())
    }
    pub(super) unsafe fn fetch(&mut self) -> Result<()> {
        self.physical = xp_web_tls_new();
        if self.physical.is_null() {
            return Err(());
        }
        fetch::xp_web_fetch(self.ptr(), &FETCH);
        xp_web_tls_delete(self.physical);
        self.physical = ptr::null_mut();
        Ok(())
    }
    pub(super) unsafe fn crypto(&mut self) -> Result<()> {
        self.physical = xp_web_crypto_new();
        if self.physical.is_null() {
            return Err(());
        }
        rpc::xp_web_crypto(self.ptr(), &CRYPTO);
        xp_web_crypto_delete(self.physical);
        self.physical = ptr::null_mut();
        Ok(())
    }
}
