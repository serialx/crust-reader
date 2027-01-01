// The shipping settings reader calls these leaves even without a radio.
// Keep the hardware identity on chip, as in the product's xp_store_key.
use base64::{STANDARD, decode_config_slice, encode_config_slice};

const SHORT: i32 = -0x002a;
const INVALID: i32 = -0x002c;

#[unsafe(no_mangle)]
unsafe extern "C" fn board_mac(out: *mut u8) {
    let mac = esp_hal::efuse::base_mac_address();
    // SAFETY: AboutHardware.cpp receives a writable six-byte destination.
    unsafe { out.copy_from_nonoverlapping(mac.as_bytes().as_ptr(), 6) }
}

// One quartet at a time so both a length query and a write validate the same
// bytes, with no allocation or uninitialized output slice. Product writers
// emit standard padded Base64 on one line.
#[unsafe(no_mangle)]
unsafe extern "C" fn board_base64_decode(
    dst: *mut u8,
    cap: usize,
    n: &mut usize,
    src: *const u8,
    len: usize,
) -> i32 {
    *n = 0;
    if len == 0 {
        return 0;
    }
    // SAFETY: the settings codec lends len encoded bytes for the call.
    let input = unsafe { core::slice::from_raw_parts(src, len) };
    let mut buf = [0u8; 3];
    let mut padded = false;
    for part in input.chunks(4) {
        if padded || part.len() != 4 {
            return INVALID;
        }
        let Ok(count) = decode_config_slice(part, STANDARD, &mut buf) else {
            return INVALID;
        };
        padded = count != 3;
        if !dst.is_null() && *n + count <= cap {
            // SAFETY: cap bytes writable, disjoint from the local scratch.
            unsafe {
                dst.wrapping_add(*n)
                    .copy_from_nonoverlapping(buf.as_ptr(), count)
            }
        }
        *n += count;
    }
    if dst.is_null() || *n > cap { SHORT } else { 0 }
}

#[unsafe(no_mangle)]
unsafe extern "C" fn board_base64_encode(
    dst: *mut u8,
    cap: usize,
    n: &mut usize,
    src: *const u8,
    len: usize,
) -> i32 {
    *n = 0;
    if len == 0 {
        return 0;
    }
    // xp_store_encode and settings::wifi::encode supply at most 48 bytes.
    if len > 48 {
        return INVALID;
    }
    // SAFETY: caller lends len bytes. Encode in initialized storage first.
    let input = unsafe { core::slice::from_raw_parts(src, len) };
    let mut buf = [0u8; 65];
    *n = encode_config_slice(input, STANDARD, &mut buf);
    if dst.is_null() || cap <= *n {
        *n += 1;
        return SHORT;
    }
    // SAFETY: cap also accommodates the terminating zero expected by mbedTLS.
    unsafe { dst.copy_from_nonoverlapping(buf.as_ptr(), *n + 1) }
    0
}

#[unsafe(no_mangle)]
unsafe extern "C" fn board_sha256(input: *const u8, len: usize, out: &mut [u8; 32]) -> bool {
    let bytes = if len == 0 {
        &[]
    } else {
        // SAFETY: the book and bookmark adapters lend len bytes for this call.
        unsafe { core::slice::from_raw_parts(input, len) }
    };
    *out = crust_board::content::hash(bytes);
    true
}
#[repr(C)]
struct Cipher {
    output: *mut u8,
    input: *const u8,
    kek: *const [u8; 32],
    iv: *const [u8; 12],
    tag: *mut [u8; 16],
    aad: *const u8,
    key_len: usize,
    aad_len: usize,
    encrypt: bool,
}

#[unsafe(no_mangle)]
unsafe extern "C" fn board_wrap(c: &Cipher) -> bool {
    if !matches!(c.key_len, 16 | 32) {
        return false;
    }
    // SAFETY: XpBookKeyCipher lends a 32-byte KEK for this operation.
    let key = unsafe { &*c.kek };
    // SAFETY: this ABI specifies a 12-byte initialization vector.
    let iv = unsafe { &*c.iv };
    // SAFETY: the authenticated header spans aad_len readable bytes.
    let aad = unsafe { core::slice::from_raw_parts(c.aad, c.aad_len) };
    let mut tag = if c.encrypt {
        [0; 16]
    } else {
        // SAFETY: the reader supplies a 16-byte authentication tag.
        unsafe { c.tag.read() }
    };
    let mut scratch = [0; 32];
    // SAFETY: key_len has been checked and the source is a borrowed key span.
    unsafe {
        c.input
            .copy_to_nonoverlapping(scratch.as_mut_ptr(), c.key_len)
    };
    let ok =
        crust_board::content::wrap(key, iv, aad, &mut scratch[..c.key_len], &mut tag, c.encrypt);
    if ok {
        // SAFETY: output has key_len writable bytes separate from scratch.
        unsafe {
            c.output
                .copy_from_nonoverlapping(scratch.as_ptr(), c.key_len)
        };
        if c.encrypt {
            // SAFETY: only writers lend writable tag storage.
            unsafe { c.tag.write(tag) };
        }
    }
    ok
}

#[unsafe(no_mangle)]
unsafe extern "C" fn xp_content_decrypt(
    key: *const u8,
    wide: bool,
    iv: &[u8; 16],
    input: *const u8,
    len: usize,
    out: *mut u8,
) -> bool {
    if !len.is_multiple_of(16) || len == 0 {
        return false;
    }
    // SAFETY: the installed-key owner checks key width before invoking this leaf.
    let key = unsafe { core::slice::from_raw_parts(key, if wide { 32 } else { 16 }) };
    // SAFETY: the caller supplies two len-byte spans. In-place use is valid.
    unsafe { input.copy_to(out, len) };
    // SAFETY: the output now holds initialized blocks under an exclusive loan.
    let buf = unsafe { core::slice::from_raw_parts_mut(out, len) };
    crust_board::content::blocks(key, iv, buf)
}
