//! Lifetime of the browser pairing RPC. The shared handler owns the input
//! loans. Encoded output lasts through the next field, DER through clear.
extern crate alloc;
use super::super::http::allocate;
use super::{Handle, Span, memory};
use alloc::{boxed::Box, vec::Vec};
use core::{cell::RefCell, ffi::CStr, fmt::Write};
use crust_board::{
    content,
    http::Buffer,
    pairing::{self, Error},
    server::codec,
};
use sha1::{Digest, Sha1};

#[derive(Default)]
struct Pairing {
    output: [Vec<u8>; 2],
    password: Vec<u8>,
    encoded: RefCell<Vec<u8>>,
    error: Buffer,
}

impl Pairing {
    fn report<T>(&mut self, result: Result<T, Error>) -> Option<T> {
        match result {
            Ok(value) => Some(value),
            Err(e) => {
                self.error = Buffer::default();
                if e == Error::Memory || write!(self.error, "{e}").is_err() {
                    memory();
                }
                None
            }
        }
    }
    fn finish(&mut self, result: Result<(Vec<u8>, Vec<u8>), Error>) -> bool {
        if let Some((first, second)) = self.report(result) {
            self.output = [first, second];
            true
        } else {
            false
        }
    }
}

#[unsafe(no_mangle)]
extern "C" fn xp_web_crypto_new() -> *mut Pairing {
    allocate(Pairing::default())
}
#[unsafe(no_mangle)]
unsafe extern "C" fn xp_web_crypto_delete(p: *mut Pairing) {
    if !p.is_null() {
        // SAFETY: the synchronous RPC relinquishes the single allocation from new.
        drop(unsafe { Box::from_raw(p) });
    }
}

#[unsafe(no_mangle)]
extern "C" fn xp_web_crypto_clear(p: &mut Pairing) {
    *p = Pairing::default();
}
#[unsafe(no_mangle)]
extern "C" fn xp_web_crypto_init(p: &mut Pairing) {
    xp_web_crypto_clear(p)
}

unsafe extern "C" {
    safe fn calloc(count: usize, size: usize) -> *mut u8;
    fn free(bytes: *mut u8);
}
#[unsafe(no_mangle)]
extern "C" fn xp_web_bytes_new(n: usize) -> *mut u8 {
    calloc(1, n)
}
#[unsafe(no_mangle)]
unsafe extern "C" fn xp_web_bytes_delete(bytes: *mut u8) {
    // SAFETY: the four application loan slots return each calloc result once.
    unsafe { free(bytes) }
}

#[unsafe(no_mangle)]
unsafe extern "C" fn xp_web_decode(text: Span, out: *mut u8, n: usize) -> i32 {
    if out.is_null() || n > i32::MAX as usize {
        return -1;
    }
    // SAFETY: rpc::decode lends the initialized loan of exactly n bytes.
    let dest = unsafe { core::slice::from_raw_parts_mut(out, n) };
    codec::decode(text.payload(), dest).map_or(-1, |m| m as i32)
}

#[unsafe(no_mangle)]
extern "C" fn xp_web_crypto_output(p: &Pairing, index: u32) -> Span {
    Span::from(&p.output[usize::from(index != 0)])
}
#[unsafe(no_mangle)]
extern "C" fn xp_web_crypto_error(p: &Pairing) -> Span {
    Span::from(p.error.bytes())
}
#[unsafe(no_mangle)]
extern "C" fn xp_web_crypto_password(p: &mut Pairing, text: Span) {
    p.password.clear();
    if p.password
        .try_reserve_exact(text.len.saturating_add(1))
        .is_err()
    {
        memory();
        return;
    }
    p.password.extend_from_slice(text.payload());
    p.password.push(0);
}
#[unsafe(no_mangle)]
extern "C" fn xp_web_crypto_encode(p: &Pairing, input: Span, out: &mut Span) -> bool {
    *out = Span::default();
    let len = input.len.div_ceil(3) * 4;
    let mut v = p.encoded.borrow_mut();
    v.clear();
    if v.try_reserve_exact(len).is_err() {
        memory();
        return false;
    }
    v.resize(len, 0);
    base64::encode_config_slice(input.payload(), base64::STANDARD, &mut v);
    *out = Span::from(&v);
    true
}

#[unsafe(no_mangle)]
unsafe extern "C" fn xp_web_random(_: Handle, out: *mut u8, len: usize) {
    // SAFETY: rpc::execute lends its initialized, nonempty output loan.
    let bytes = unsafe { core::slice::from_raw_parts_mut(out, len) };
    esp_hal::rng::Rng::new().read(bytes);
}
#[unsafe(no_mangle)]
extern "C" fn xp_web_hash(_: Handle, sha1: bool, data: Span, out: &mut [u8; 32]) {
    if sha1 {
        out[..20].copy_from_slice(&Sha1::digest(data.payload()))
    } else {
        *out = content::hash(data.payload())
    }
}

#[unsafe(no_mangle)]
unsafe extern "C" fn xp_web_encrypt(key: Span, iv: Span, out: *mut u8, len: usize) -> i32 {
    if out.is_null() {
        return -2;
    }
    // SAFETY: rpc::execute initialized len bytes including PKCS#7 padding.
    let bytes = unsafe { core::slice::from_raw_parts_mut(out, len) };
    if codec::encrypt(key.payload(), iv.payload(), bytes) {
        1
    } else {
        -1
    }
}
#[unsafe(no_mangle)]
unsafe extern "C" fn xp_web_decrypt(
    _: Handle,
    key: Span,
    iv: Span,
    data: Span,
    out: *mut u8,
) -> bool {
    let Ok(iv) = iv.payload().try_into() else {
        return false;
    };
    if out.is_null() {
        return false;
    }
    // SAFETY: rpc::execute supplies a separate loan as large as data or a live empty slot.
    let dest = unsafe { core::slice::from_raw_parts_mut(out, data.len) };
    dest.copy_from_slice(data.payload());
    content::blocks(key.payload(), iv, dest)
}

#[unsafe(no_mangle)]
extern "C" fn xp_web_generate(p: &mut Pairing) -> bool {
    p.finish(pairing::generate())
}

#[unsafe(no_mangle)]
extern "C" fn xp_web_extract(p: &mut Pairing, der: Span) -> bool {
    let Ok(password) = CStr::from_bytes_until_nul(&p.password) else {
        return false;
    };
    let result = pairing::extract(der.payload(), password);
    p.finish(result)
}
#[unsafe(no_mangle)]
extern "C" fn xp_web_private(p: &mut Pairing, key: Span, data: Span, out: &mut [u8; 512]) -> isize {
    p.report(pairing::decrypt(key.payload(), data.payload(), out))
        .map_or(-1, |n| n as isize)
}
#[unsafe(no_mangle)]
extern "C" fn xp_web_public(p: &mut Pairing, key: Span, data: Span, out: &mut [u8; 512]) -> isize {
    p.report(pairing::encrypt(key.payload(), data.payload(), out))
        .map_or(-1, |n| n as isize)
}
#[unsafe(no_mangle)]
extern "C" fn xp_web_sign(p: &mut Pairing, key: Span, hash: Span, out: &mut [u8; 128]) -> bool {
    let Ok(hash) = hash.payload().try_into() else {
        return false;
    };
    p.report(pairing::sign(key.payload(), hash, out)).is_some()
}
