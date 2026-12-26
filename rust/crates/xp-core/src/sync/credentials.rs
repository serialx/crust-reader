#![allow(unsafe_code)]
// SAFETY(unsafe_code): the diagnostic sink is the native store's callback.
pub type Diagnostic = Option<unsafe extern "C" fn(*mut core::ffi::c_void, u32, u32)>;
pub const DEFAULT: &[u8] = b"https://sync.crosspointreader.com";
pub const LEGACY: &[u8] = b"https://sync.koreader.rocks:443";
pub fn base_url(url: &[u8]) -> (&[u8], bool) {
    let url = if url.is_empty() { DEFAULT } else { url };
    let prefix = !url.windows(3).any(|w| w == b"://");
    let end = url.iter().rposition(|&b| b != b'/').map_or(0, |n| n + 1);
    if prefix && end == 0 {
        (b"http:", false)
    } else {
        (&url[..end], prefix)
    }
}
pub fn server_type(v: u8) -> u8 {
    if v <= 2 {
        v
    } else {
        1
    }
}
pub fn behavior(v: u8) -> u8 {
    if v <= 1 {
        v
    } else {
        0
    }
}
