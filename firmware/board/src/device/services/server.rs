use super::*;

#[unsafe(no_mangle)]
extern "C" fn xp_web_ticks() -> u32 {
    super::super::millis()
}
#[unsafe(no_mangle)]
extern "C" fn xp_web_watchdog() {
    super::super::protection::frame_completed();
}

#[unsafe(no_mangle)]
extern "C" fn xp_web_yield() {
    super::super::yield_task();
}
#[unsafe(no_mangle)]
extern "C" fn xp_web_delay(ms: u32) {
    super::super::delay(ms);
}
impl Span {
    // All inbound text and payloads are loaned for the enclosing synchronous call.
    fn payload(&self) -> &[u8] {
        if self.len == 0 {
            return &[];
        }
        // SAFETY: xp_web_physical.h supplies len readable bytes until return.
        unsafe { core::slice::from_raw_parts(self.data, self.len) }
    }
}

#[unsafe(no_mangle)]
extern "C" fn xp_web_heap() -> i32 {
    esp_alloc::HEAP.free() as i32
}

#[unsafe(no_mangle)]
extern "C" fn xp_web_serial(_: Handle, out: &mut [u8; 32]) -> bool {
    // IDF USER_DATA covers all 256 bits of block 3. The HAL lists four fields.
    use esp_hal::efuse::*;
    out[..24].copy_from_slice(&read_field_le::<[u8; 24]>(BLOCK_USR_DATA));
    out[24] = read_field_le(RESERVED_3_192);
    out[25..31].copy_from_slice(&read_field_le::<[u8; 6]>(CUSTOM_MAC));
    out[31] = read_field_le(RESERVED_3_248);
    true
}

#[unsafe(no_mangle)]
extern "C" fn xp_web_sha1(key: Span, guid: Span, out: &mut [u8; 20]) {
    if key.len == 24 && guid.len == 36 {
        *out = crust_board::server::websocket_hash(key.payload(), guid.payload());
    }
}

#[unsafe(no_mangle)]
extern "C" fn xp_web_sha256(data: Span, out: &mut [u8; 32]) -> bool {
    *out = crust_board::content::hash(data.payload());
    true
}

mod crypto;
mod listeners;
mod network;
mod outbound;
mod runner;
mod socket;
pub(crate) use runner::serve;
use runner::{Action, submit};

const NO_MEMORY: i32 = -4;

fn call(op: socket::Op<'_>) -> i32 {
    submit(Action::Socket(op))
}

// The app serializes handlers. Return an allocation failure to the caller
// that owns the popup or the first HTTP status line, before consuming a
// fallback error from an infallible callback in the old ABI.
fn memory() {
    crust_application::web_allocation_failed();
}
