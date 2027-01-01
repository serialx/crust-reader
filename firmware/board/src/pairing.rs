//! Compatibility for the browser pairing RPC. The old release exposes the
//! library's PKCS#12 diagnostics to callers, including the numeric result.
//! No caller owns a library allocation or retains a pointer into the request.
extern crate alloc;
use alloc::vec::Vec;
use core::{
    ffi::{CStr, c_char, c_int, c_void},
    fmt,
    ptr::{self, NonNull},
};

type Native = *mut c_void;
unsafe extern "C" {
    fn crust_pair_open() -> Native;
    fn crust_pair_close(pair: Native);
    fn crust_pair_generate(
        pair: Native,
        public: *mut u8,
        public_len: *mut u32,
        private: *mut u8,
        private_len: *mut u32,
    ) -> c_int;
    fn crust_pair_private(
        pair: Native,
        key: *mut u8,
        n: u32,
        data: *const u8,
        len: u32,
        out: *mut u8,
        cap: u32,
        sign: c_int,
    ) -> c_int;
    fn crust_pair_public(
        pair: Native,
        key: *const u8,
        n: u32,
        data: *const u8,
        len: u32,
        out: *mut u8,
        cap: u32,
        bits: *mut c_int,
    ) -> c_int;
    fn crust_pair_cert(der: *const u8, len: u32, spki: *mut u8, n: *mut u32) -> c_int;
    safe fn crust_pair_memory(rc: c_int) -> c_int;
    fn wc_PKCS12_new() -> Native;
    fn wc_PKCS12_free(p: Native);
    fn wc_d2i_PKCS12(der: *const u8, n: u32, p: Native) -> c_int;
    fn wc_PKCS12_parse(
        p: Native,
        password: *const c_char,
        key: *mut *mut u8,
        key_len: *mut u32,
        cert: *mut *mut u8,
        cert_len: *mut u32,
        ca: Native,
    ) -> c_int;
    fn crust_pair_release(key: *mut u8, cert: *mut u8);
}

#[derive(Debug, PartialEq)]
pub enum Error {
    Memory,
    Invalid,
    Generate(i32),
    Certificate(i32),
    Decode,
    Encrypt(i32, i32),
    Der(i32, usize),
    Bundle(i32, u32, u32, usize),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match *self {
            Self::Memory => f.write_str("Memory error"),
            Self::Invalid => f.write_str("invalid input"),
            Self::Generate(n) => write!(f, "wc_MakeRsaKey rc={n}"),
            Self::Certificate(n) => write!(f, "wc_ParseCert rc={n}; spki scan failed"),
            Self::Decode => f.write_str("wc_RsaPublicKeyDecode failed"),
            Self::Encrypt(n, bits) => write!(f, "wc_RsaPublicEncrypt rc={n} modbits={bits} SW"),
            Self::Der(n, len) => write!(f, "wc_d2i_PKCS12 rc={n} len={len}"),
            Self::Bundle(n, k, c, p) => {
                write!(f, "wc_PKCS12_parse rc={n} keyLen={k} certLen={c} pwLen={p}")
            }
        }
    }
}

type Result<T> = core::result::Result<T, Error>;
type Output = (Vec<u8>, Vec<u8>);
struct Key(NonNull<c_void>);
impl Key {
    fn open() -> Result<Self> {
        // SAFETY: the library creates an initialized, exclusive key and RNG.
        NonNull::new(unsafe { crust_pair_open() })
            .map(Self)
            .ok_or(Error::Memory)
    }
}
impl Drop for Key {
    fn drop(&mut self) {
        // SAFETY: this owner releases exactly one successful open.
        unsafe { crust_pair_close(self.0.as_ptr()) }
    }
}
fn storage(n: usize) -> Result<Vec<u8>> {
    let mut v = Vec::new();
    v.try_reserve_exact(n).map_err(|_| Error::Memory)?;
    v.resize(n, 0);
    Ok(v)
}

fn check(code: i32) -> Result<()> {
    if crust_pair_memory(code) != 0 {
        Err(Error::Memory)
    } else {
        Ok(())
    }
}

const RSA_ID: &[u8] = &[0x30, 13, 6, 9, 42, 134, 72, 134, 247, 13, 1, 1, 1, 5, 0];

fn der_length(n: usize) -> Result<([u8; 3], usize)> {
    let [high, low] = u16::try_from(n).map_err(|_| Error::Invalid)?.to_be_bytes();
    Ok(match n {
        0..128 => ([low, 0, 0], 1),
        128..256 => ([0x81, low, 0], 2),
        _ => ([0x82, high, low], 3),
    })
}

fn pkcs8(key: &[u8]) -> Result<Vec<u8>> {
    let (inner, n) = der_length(key.len())?;
    let size = 3 + RSA_ID.len() + 1 + n + key.len();
    let (outer, m) = der_length(size)?;
    let mut out = Vec::new();
    out.try_reserve_exact(size + m + 1)
        .map_err(|_| Error::Memory)?;
    out.push(0x30);
    out.extend_from_slice(&outer[..m]);
    out.extend_from_slice(&[2, 1, 0]);
    out.extend_from_slice(RSA_ID);
    out.push(4);
    out.extend_from_slice(&inner[..n]);
    out.extend_from_slice(key);
    Ok(out)
}

pub fn generate() -> Result<Output> {
    let pair = Key::open()?;
    let mut public = storage(256)?;
    let mut private = storage(1024)?;
    let mut a = public.len() as u32;
    let mut b = private.len() as u32;
    // SAFETY: the library receives two disjoint initialized buffers with exact capacities.
    let n = unsafe {
        crust_pair_generate(
            pair.0.as_ptr(),
            public.as_mut_ptr(),
            &mut a,
            private.as_mut_ptr(),
            &mut b,
        )
    };
    check(n)?;
    if n <= 0 || a as usize > public.len() || b as usize > private.len() {
        return Err(Error::Generate(n));
    }
    public.truncate(a as usize);
    Ok((public, pkcs8(&private[..b as usize])?))
}

fn private(key: &[u8], data: &[u8], out: &mut [u8], sign: bool) -> Result<usize> {
    if key.is_empty() || data.is_empty() || data.len() > 512 || key.len() > u32::MAX as usize {
        return Err(Error::Invalid);
    }
    let pair = Key::open()?;
    let mut copy = storage(key.len())?;
    copy.copy_from_slice(key);
    // SAFETY: ToTraditional mutates only the owned copy. Input and output
    // are disjoint, with their actual lengths and no retained pointers.
    let n = unsafe {
        crust_pair_private(
            pair.0.as_ptr(),
            copy.as_mut_ptr(),
            copy.len() as u32,
            data.as_ptr(),
            data.len() as u32,
            out.as_mut_ptr(),
            out.len() as u32,
            sign.into(),
        )
    };
    check(n)?;
    if n <= 0 || n as usize > out.len() {
        return Err(Error::Invalid);
    }
    Ok(n as usize)
}

pub fn decrypt(key: &[u8], data: &[u8], out: &mut [u8; 512]) -> Result<usize> {
    private(key, data, out, false)
}
pub fn sign(key: &[u8], hash: &[u8; 20], out: &mut [u8; 128]) -> Result<()> {
    if private(key, hash, out, true)? != out.len() {
        return Err(Error::Invalid);
    }
    Ok(())
}

// Some of the release's certificates are outside the small certificate
// parser's profile. It also accepts a complete RSA SPKI in this field.
fn spki(der: &[u8]) -> Option<&[u8]> {
    for (i, id) in der.windows(13).enumerate() {
        if id != &RSA_ID[..13] {
            continue;
        }
        for width in [1, 2] {
            let Some(start) = i.checked_sub(2 + width) else {
                continue;
            };
            let obj = &der[start..];
            if obj[..2] != [0x30, 0x80 + width as u8] {
                continue;
            }
            let n = obj[2..2 + width]
                .iter()
                .fold(0usize, |n, &b| n * 256 + usize::from(b));
            if let Some(key) = obj.get(..2 + width + n) {
                return Some(key);
            }
        }
    }
    None
}

pub fn encrypt(cert: &[u8], data: &[u8], out: &mut [u8; 512]) -> Result<usize> {
    let mut public = [0; 512];
    let mut n = public.len() as u32;
    let cert_len = u32::try_from(cert.len()).map_err(|_| Error::Invalid)?;
    let data_len = u32::try_from(data.len()).map_err(|_| Error::Invalid)?;
    // SAFETY: cert is readable and the destination is an independent 512-byte buffer.
    let rc = unsafe { crust_pair_cert(cert.as_ptr(), cert_len, public.as_mut_ptr(), &mut n) };
    check(rc)?;
    let key = if rc == 0 {
        public.get(..n as usize).ok_or(Error::Decode)?
    } else {
        spki(cert).ok_or(Error::Certificate(rc))?
    };
    let pair = Key::open()?;
    let mut bits = 0;
    // SAFETY: no input aliases the 512-byte output or the local size field.
    let rc = unsafe {
        crust_pair_public(
            pair.0.as_ptr(),
            key.as_ptr(),
            key.len() as u32,
            data.as_ptr(),
            data_len,
            out.as_mut_ptr(),
            out.len() as u32,
            &mut bits,
        )
    };
    check(rc)?;
    if bits == 0 {
        return Err(Error::Decode);
    }
    if rc <= 0 || rc as usize > out.len() {
        return Err(Error::Encrypt(rc, bits));
    }
    Ok(rc as usize)
}

struct Bundle {
    handle: NonNull<c_void>,
    key: *mut u8,
    cert: *mut u8,
}
impl Drop for Bundle {
    fn drop(&mut self) {
        // SAFETY: both nullable outputs belong to this parse attempt, even on failure.
        unsafe { crust_pair_release(self.key, self.cert) };
        // SAFETY: the bundle is live, unique and no longer in use.
        unsafe { wc_PKCS12_free(self.handle.as_ptr()) }
    }
}
pub fn extract(der: &[u8], password: &CStr) -> Result<Output> {
    let size = u32::try_from(der.len()).map_err(|_| Error::Invalid)?;
    // SAFETY: the returned object, if present, has one owner.
    let handle = NonNull::new(unsafe { wc_PKCS12_new() }).ok_or(Error::Memory)?;
    let mut bundle = Bundle {
        handle,
        key: ptr::null_mut(),
        cert: ptr::null_mut(),
    };
    // SAFETY: the slice remains live until after the bundle is dropped.
    let rc = unsafe { wc_d2i_PKCS12(der.as_ptr(), size, handle.as_ptr()) };
    check(rc)?;
    if rc != 0 {
        return Err(Error::Der(rc, der.len()));
    }
    let (mut key_len, mut cert_len) = (0, 0);
    // SAFETY: password is terminated. All four output slots are exclusive.
    // A null CA-list argument tells wolfCrypt to omit that optional output.
    let rc = unsafe {
        wc_PKCS12_parse(
            handle.as_ptr(),
            password.as_ptr(),
            &mut bundle.key,
            &mut key_len,
            &mut bundle.cert,
            &mut cert_len,
            ptr::null_mut(),
        )
    };
    check(rc)?;
    if rc < 0 || bundle.key.is_null() || bundle.cert.is_null() {
        return Err(Error::Bundle(
            rc,
            key_len,
            cert_len,
            password.to_bytes().len(),
        ));
    }
    // SAFETY: successful parse supplied key_len initialized bytes until drop.
    let key = unsafe { core::slice::from_raw_parts(bundle.key, key_len as usize) };
    // SAFETY: successful parse supplied cert_len initialized bytes until drop.
    let cert = unsafe { core::slice::from_raw_parts(bundle.cert, cert_len as usize) };
    let mut copy = storage(cert.len())?;
    copy.copy_from_slice(cert);
    Ok((pkcs8(key)?, copy))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn browser_pair_and_failures() {
        let (public, private) = generate().unwrap();
        assert!(spki(&public).is_some());
        let mut encrypted = [0; 512];
        let n = encrypt(&public, b"pair", &mut encrypted).unwrap();
        assert_eq!(n, 128);
        let mut decoded = [0; 512];
        let n = decrypt(&private, &encrypted[..n], &mut decoded).unwrap();
        assert_eq!(n, 128);
        assert_eq!(&decoded[n - 4..n], b"pair");
        assert!(sign(&private, &[0; 20], &mut [0; 128]).is_ok());
        assert!(sign(&[], &[0; 20], &mut [0; 128]).is_err());
        assert!(encrypt(b"bad", b"x", &mut encrypted).is_err());
        assert!(matches!(extract(b"bad", c""), Err(Error::Der(_, 3))));
    }
}
