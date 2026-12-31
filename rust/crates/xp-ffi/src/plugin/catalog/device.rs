//! The catalog uses the event driver's synchronous SDK storage. Only the
//! requested session, response limit and optional destination differ.
use super::super::{with_exchange, Exchange, Transport};
use super::*;

unsafe extern "C" {
    fn xp_plugin_catalog_prepare(
        storage: &mut Exchange,
        session: Context,
        url: Span,
        method: Span,
        body: Span,
        limit: usize,
        dest: *const c_char,
        ops: *mut Transport,
    );
}

/// # Safety
/// The caller keeps the SDK session and optional terminated destination
/// alive until this function returns. The request lends its bytes for send.
pub unsafe fn run(
    session: Context,
    request: &Spec,
    limit: usize,
    dest: *const c_char,
) -> Result<(i32, Bytes), Error> {
    // Preserve the fallible reservation for two spans per header. Consume
    // this list before taking the radio, after the SDK has copied each pair.
    let mut headers = Vec::new();
    headers
        .try_reserve_exact(request.headers.len())
        .map_err(|_| Error::Sink)?;
    headers.extend(request.headers.iter().map(|(k, v)| (&k[..], &v[..])));
    with_exchange(headers.len(), |storage| {
        for (key, value) in headers {
            storage.header(key, value);
        }
        let mut ops = MaybeUninit::uninit();
        // SAFETY: prepare initializes ops in place. The SDK borrows all
        // inputs through close, then with_exchange drops its storage.
        xp_plugin_catalog_prepare(
            storage,
            session,
            span(&request.url),
            span(&request.method),
            span(&request.body),
            limit,
            dest,
            ops.as_mut_ptr(),
        );
        let t = ops.assume_init_ref();
        let mut body = Bytes::new();
        match exchange(&*t.leaves, t.ctx, t.send, t.close, Some(&mut body)) {
            Ok(response) => Ok((response.status, body)),
            Err(ExchangeError::Failed) => Ok((-1, body)),
            Err(ExchangeError::Memory) => Err(Error::Sink),
        }
    })
}

/// A span over bytes that outlive the native call.
pub fn span(bytes: &[u8]) -> Span {
    Span::new(bytes)
}
