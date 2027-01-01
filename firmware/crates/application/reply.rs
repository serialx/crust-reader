// The bare radio can fail inside a synchronous callback that has no error
// return. Consume its allocation flag at the first attempt to send a status.
// The wire owner still handles response framing and already-sent headers.
use super::{wire, xp_web_memory_error, CStr, WireReply, Write};

#[derive(Default)]
pub(super) struct Reply(WireReply);

impl core::ops::Deref for Reply {
    type Target = WireReply;
    fn deref(&self) -> &Self::Target {
        &self.0
    }
}
impl core::ops::DerefMut for Reply {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.0
    }
}
impl Reply {
    pub(super) fn send(
        &mut self,
        out: &mut impl Write,
        minor: u8,
        status: u16,
        mime: &[u8],
        body: &[u8],
    ) {
        if crate::take_web_allocation_failure() {
            // SAFETY: this translation is a terminated string in firmware storage.
            let message = unsafe { CStr::from_ptr(xp_web_memory_error()) };
            self.0
                .send(out, minor, 503, b"text/plain", message.to_bytes());
        } else {
            self.0.send(out, minor, status, mime, body);
        }
    }
    pub(super) fn finish(self, out: &mut impl Write) -> wire::Result<()> {
        self.0.finish(out)
    }
}
