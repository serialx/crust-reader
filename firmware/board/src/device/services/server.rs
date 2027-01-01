use super::*;

unavailable! {
    hal_web_accept(i32,bool) -> i32 = -1;
    hal_web_available(i32) -> i32 = -1;
    hal_web_close(i32) -> i32 = -1;
    hal_web_connected(i32) -> i32 = -1;
    hal_web_listen(u16) -> i32 = -1;
    hal_web_no_delay(i32,bool) -> i32 = -1;
    hal_web_readable(i32,u32) -> i32 = -1;
    hal_web_receive(i32,*mut u8,usize,u32) -> i32 = -1;
    hal_web_receive_from(i32,*mut u8,usize,Handle) -> i32 = -1;
    hal_web_send(i32,*const u8,usize,u32) -> i32 = -1;
    hal_web_send_to(i32,*const u8,usize,ReadOnly) -> i32 = -1;
    hal_web_shutdown(i32) -> i32 = -1;
    hal_web_udp(u16) -> i32 = -1;
    xp_web_ap();
    xp_web_ap_begin() -> bool = false;
    xp_web_ap_end();
    xp_web_bytes_delete(*mut u8);
    xp_web_bytes_new(usize) -> *mut u8 = Default::default();
    xp_web_crypto_clear(Handle);
    xp_web_crypto_delete(Handle);
    xp_web_crypto_encode(Handle,Span,Handle) -> bool = false;
    xp_web_crypto_error(Handle) -> Span = Default::default();
    xp_web_crypto_init(Handle);
    xp_web_crypto_new() -> Handle = Default::default();
    xp_web_crypto_output(Handle,u32) -> Span = Default::default();
    xp_web_crypto_password(Handle,Span);
    xp_web_decode(Span,*mut u8,usize) -> i32 = -1;
    xp_web_decrypt(Handle,Span,Span,Span,*mut u8) -> bool = false;
    xp_web_dns_next(Handle);
    xp_web_dns_start() -> Handle = Default::default();
    xp_web_dns_stop(Handle);
    xp_web_encrypt(Span,Span,*mut u8,usize) -> i32 = -1;
    xp_web_extract(Handle,Span) -> bool = false;
    xp_web_fetch_path(Handle,u32) -> Span = Default::default();
    xp_web_fetch_prepare(Handle,u32,Span);
    xp_web_fetch_run(Handle,usize,*const c_char,Span,Handle,ReadOnly,bool) -> Fetch = Fetch { status:-1, ..Default::default() };
    xp_web_generate(Handle) -> bool = false;
    xp_web_hash(Handle,bool,Span,*mut u8);
    xp_web_hostname() -> *const c_char = Default::default();
    xp_web_mdns_end();
    xp_web_mdns_start();
    xp_web_off();
    xp_web_private(Handle,Span,Span,*mut u8) -> isize = -1;
    xp_web_public(Handle,Span,Span,*mut u8) -> isize = -1;
    xp_web_radio_mode() -> u32 = 0;
    xp_web_random(Handle,*mut u8,usize);
    xp_web_relay_header(ReadOnly,usize) -> Header = Default::default();
    xp_web_relay_prepare(Handle,Span,Span,Span);
    xp_web_relay_stream(Handle,u8,Handle,ReadOnly) -> bool = false;
    xp_web_rssi() -> i32 = -1;
    xp_web_sign(Handle,Span,Span,*mut u8) -> bool = false;
    xp_web_ssid(bool,*mut u8);
    xp_web_sta();
    xp_web_station_connected() -> bool = false;
    xp_web_ticks() -> u32 = super::super::millis();
    xp_web_tls_delete(Handle);
    xp_web_tls_header(Handle,Header);
    xp_web_tls_new() -> Handle = Default::default();
    xp_web_watchdog();
    xp_web_wifi_awake();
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
    fn bytes(&self) -> &[u8] {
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
        *out = crust_board::server::websocket_hash(key.bytes(), guid.bytes());
    }
}

#[unsafe(no_mangle)]
extern "C" fn xp_web_sha256(data: Span, out: &mut [u8; 32]) -> bool {
    *out = crust_board::content::hash(data.bytes());
    true
}

/// NETS runs listeners inside this borrow. The radio owner drops the
/// future (and every socket it owns) before changing modes or stopping.
pub(crate) async fn serve(_stack: embassy_net::Stack<'_>, _mode: crust_board::radio::Mode) {
    core::future::pending::<()>().await;
}
