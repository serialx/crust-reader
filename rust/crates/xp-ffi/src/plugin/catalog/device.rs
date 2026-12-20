//! Device transport for the Rust plugin catalog. A native physical leaf
//! prepares the same pluginhttp exchange the native catalog ran (openClient,
//! session reuse, sinks and limits); this runs it through xp_plugin_exchange
//! exactly as pluginhttp::request and requestToFile did, and copies a DRAM
//! body out before the exchange is released.
use super::*;

pub use super::super::Transport;

struct Capture {
    ctx: Context,
    send: SendRequest,
    close: unsafe extern "C" fn(Context, *const Response),
    body: Bytes,
    memory: bool,
}

unsafe extern "C" fn send(
    p: Context,
    receive: unsafe extern "C" fn(usize, usize, usize, *mut usize) -> bool,
    out: *mut Response,
) -> bool {
    let c = &mut *p.cast::<Capture>();
    let sent = (c.send)(c.ctx, receive, out);
    let r = &mut *out;
    // Only a body that xp_plugin_exchange accepts is read back.
    if sent && !r.failed && r.status >= 0 && r.complete {
        let body = r.body.bytes();
        if c.body.try_reserve_exact(body.len()).is_err() {
            c.memory = true;
            r.failed = true;
        } else {
            c.body.extend_from_slice(body);
        }
    }
    sent
}
unsafe extern "C" fn close(p: Context, failure: *const Response) {
    let c = &*p.cast::<Capture>();
    (c.close)(c.ctx, failure)
}

/// Run a prepared transport. The caller releases its storage afterwards.
/// The flag is set when the body copy could not be allocated.
///
/// # Safety
/// The transport and its storage stay valid through this call.
pub unsafe fn run(transport: &Transport) -> (i32, Bytes, bool) {
    let mut capture = Capture {
        ctx: transport.ctx,
        send: transport.send,
        close: transport.close,
        body: Bytes::new(),
        memory: false,
    };
    let status = xp_plugin_exchange(
        &*transport.leaves,
        core::ptr::from_mut(&mut capture).cast(),
        send,
        close,
        Span::new(&[]),
        core::ptr::null_mut(),
    );
    (status, capture.body, capture.memory)
}

/// A span over bytes that outlive the native call.
pub fn span(bytes: &[u8]) -> Span {
    Span::new(bytes)
}
