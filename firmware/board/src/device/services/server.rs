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

unsafe extern "C" {
    fn xp_native_sd_file_read(slot: Handle, data: *mut u8, len: usize) -> i32;
    fn xp_native_sd_file_seek(slot: Handle, offset: u32) -> u8;
}

/// The HTTP ETag uses the product's lowercase MD5 of the open plugin file.
/// Rewind before the same handler streams the response from this slot.
#[unsafe(no_mangle)]
unsafe extern "C" fn xp_web_file_digest(slot: Handle, hex: &mut [u8; 33]) -> bool {
    let mut digest = esp_hal::rom::md5::Context::new();
    let mut buffer = [0; 128];
    loop {
        // SAFETY: the handler lends its open file slot and the scratch array
        // is writable through this synchronous read.
        let n = unsafe { xp_native_sd_file_read(slot, buffer.as_mut_ptr(), buffer.len()) };
        if n == 0 {
            break;
        }
        let Some(data) = buffer.get(..n as usize) else {
            return false;
        };
        digest.consume(data);
    }
    // SAFETY: the same open file is exclusively borrowed until we return.
    if unsafe { xp_native_sd_file_seek(slot, 0) } == 0 {
        return false;
    }
    const DIGITS: &[u8; 16] = b"0123456789abcdef";
    for (pair, byte) in hex
        .as_chunks_mut::<2>()
        .0
        .iter_mut()
        .zip(digest.compute().0)
    {
        pair[0] = DIGITS[usize::from(byte >> 4)];
        pair[1] = DIGITS[usize::from(byte & 15)];
    }
    hex[32] = 0;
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

// TCP plus discovery, captive DNS, mDNS and the DHCP server.
pub(crate) const SOCKETS: usize = listeners::COUNT + 4;
// The server loop handles one operation at a time, including UDP replies.
static WAIT: crust_board::socket_wait::SocketWait = crust_board::socket_wait::SocketWait::new();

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
