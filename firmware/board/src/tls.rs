//! Temporary TLS 1.2/1.3 transport. The caller owns the stream, and the C
//! library can borrow it only for one blocking operation at a time. This
//! implements the product's unverified, encrypted HTTP mode.
use crate::http::{Error, Result, Stream};
use core::{
    ffi::{c_int, c_void},
    ptr::{self, NonNull},
};
#[cfg(not(target_os = "none"))]
extern crate std;

unsafe extern "C" {
    fn crust_tls_new(host: *const u8, len: u16, fallback: c_int) -> *mut c_void;
    fn crust_tls_drop(ssl: *mut c_void);
    fn crust_tls_bind(ssl: *mut c_void, io: *mut c_void);
    fn wolfSSL_connect(ssl: *mut c_void) -> c_int;
    fn wolfSSL_read(ssl: *mut c_void, buf: *mut u8, len: c_int) -> c_int;
    fn wolfSSL_write(ssl: *mut c_void, buf: *const u8, len: c_int) -> c_int;
}

#[unsafe(no_mangle)]
extern "C" fn crust_tls_micros() -> u64 {
    #[cfg(target_os = "none")]
    {
        esp_hal::time::Instant::now()
            .duration_since_epoch()
            .as_micros()
    }
    #[cfg(not(target_os = "none"))]
    {
        static START: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();
        START
            .get_or_init(std::time::Instant::now)
            .elapsed()
            .as_micros() as u64
    }
}
#[cfg(not(target_os = "none"))]
#[unsafe(no_mangle)]
extern "C" fn crust_tls_epoch() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs() as i64
}

#[unsafe(no_mangle)]
unsafe extern "C" fn crust_tls_seed(out: *mut u8, len: u32) -> c_int {
    if len == 0 {
        return 0;
    }
    if out.is_null() {
        return -1;
    }
    // SAFETY: wolfCrypt requests exactly len bytes into its own seed buffer.
    let bytes = unsafe { core::slice::from_raw_parts_mut(out, len as usize) };
    #[cfg(target_os = "none")]
    esp_hal::rng::Rng::new().read(bytes);
    #[cfg(not(target_os = "none"))]
    {
        use std::io::Read;
        if std::fs::File::open("/dev/urandom")
            .and_then(|mut f| f.read_exact(bytes))
            .is_err()
        {
            return -1;
        }
    }
    0
}

struct Loan<'a> {
    stream: &'a mut dyn Stream,
    failure: Option<Error>,
}
impl Loan<'_> {
    fn report(&mut self, result: Result<usize>) -> c_int {
        match result {
            Ok(0) => -5,
            Ok(n) => n as c_int,
            Err(e) => {
                self.failure = Some(e);
                -3
            }
        }
    }
}

#[unsafe(no_mangle)]
unsafe extern "C" fn crust_tls_recv(
    _ssl: *mut c_void,
    p: *mut u8,
    len: c_int,
    io: *mut c_void,
) -> c_int {
    if io.is_null() || p.is_null() || len <= 0 {
        return -1;
    }
    // SAFETY: perform binds a live Loan until this synchronous call returns.
    let loan = unsafe { &mut *io.cast::<Loan<'_>>() };
    // SAFETY: the receive callback provides len bytes of writable storage.
    let out = unsafe { core::slice::from_raw_parts_mut(p, len as usize) };
    let result = loan.stream.read(out);
    loan.report(result)
}
#[unsafe(no_mangle)]
unsafe extern "C" fn crust_tls_send(
    _ssl: *mut c_void,
    p: *const u8,
    len: c_int,
    io: *mut c_void,
) -> c_int {
    if io.is_null() || p.is_null() || len <= 0 {
        return -1;
    }
    // SAFETY: perform binds a live Loan for the duration of this call.
    let loan = unsafe { &mut *io.cast::<Loan<'_>>() };
    // SAFETY: the send callback lends a readable range of len bytes.
    let bytes = unsafe { core::slice::from_raw_parts(p, len as usize) };
    let result = loan.stream.write_all(bytes).map(|()| bytes.len());
    loan.report(result)
}

// The product builds wolfSSL in SINGLE_THREADED mode. Keep its global
// allocator and initialisation exclusive even when called from host tests.
#[cfg(not(target_os = "none"))]
use core::sync::atomic::{AtomicBool, Ordering};
#[cfg(target_os = "none")]
use portable_atomic::{AtomicBool, Ordering};
static ACTIVE: AtomicBool = AtomicBool::new(false);
static OOM: AtomicBool = AtomicBool::new(false);

#[unsafe(no_mangle)]
extern "C" fn crust_tls_alloc_failed() {
    OOM.store(true, Ordering::Relaxed);
}

struct Lease;
impl Lease {
    fn take() -> Result<Self> {
        if ACTIVE.swap(true, Ordering::Acquire) {
            return Err(Error::Network);
        }
        OOM.store(false, Ordering::Relaxed);
        Ok(Self)
    }
    fn check(&self) -> Result<()> {
        if OOM.load(Ordering::Relaxed) {
            Err(Error::Memory)
        } else {
            Ok(())
        }
    }
}
impl Drop for Lease {
    fn drop(&mut self) {
        ACTIVE.store(false, Ordering::Release);
    }
}

pub struct Session<S> {
    lease: Lease,
    ssl: NonNull<c_void>,
    stream: S,
}
impl<S: Stream> Session<S> {
    pub fn open(stream: S, host: &str, fallback: bool) -> Result<Self> {
        let lease = Lease::take()?;
        let n = host.len().try_into().map_err(|_| Error::Invalid)?;
        // SAFETY: the library copies the host with explicit length for SNI.
        let raw = unsafe { crust_tls_new(host.as_ptr(), n, fallback.into()) };
        let ssl = NonNull::new(raw).ok_or(Error::Memory)?;
        let mut session = Self { lease, ssl, stream };
        session.lease.check()?;
        let connected = session.perform(|ssl| {
            // SAFETY: initial handshake on the exclusively borrowed session.
            unsafe { wolfSSL_connect(ssl) }
        })?;
        if connected != 1 {
            return Err(Error::Network);
        }
        Ok(session)
    }

    fn perform(&mut self, f: impl FnOnce(*mut c_void) -> c_int) -> Result<usize> {
        let mut loan = Loan {
            stream: &mut self.stream,
            failure: None,
        };
        let ssl = self.ssl.as_ptr();
        // SAFETY: this session is exclusive and the callbacks cannot run
        // outside the synchronous wolfSSL call below.
        unsafe { crust_tls_bind(ssl, ptr::from_mut(&mut loan).cast()) };
        let result = f(ssl);
        // SAFETY: the operation has returned. Revoke both I/O pointers
        // before the stream or the session can move.
        unsafe { crust_tls_bind(ssl, ptr::null_mut()) };
        self.lease.check()?;
        if let Some(e) = loan.failure {
            return Err(e);
        }
        usize::try_from(result).map_err(|_| Error::Network)
    }
}

impl<S: Stream> Stream for Session<S> {
    fn read(&mut self, bytes: &mut [u8]) -> Result<usize> {
        let len = bytes.len().try_into().map_err(|_| Error::Invalid)?;
        self.perform(|ssl| {
            // SAFETY: the exclusive output span lasts through this read.
            unsafe { wolfSSL_read(ssl, bytes.as_mut_ptr(), len) }
        })
    }
    fn write(&mut self, bytes: &[u8]) -> Result<usize> {
        let len = bytes.len().try_into().map_err(|_| Error::Invalid)?;
        self.perform(|ssl| {
            // SAFETY: the input span lasts through this write.
            unsafe { wolfSSL_write(ssl, bytes.as_ptr(), len) }
        })
    }
}
impl<S> Drop for Session<S> {
    fn drop(&mut self) {
        // SAFETY: exactly one owner of the session and its context.
        unsafe { crust_tls_drop(self.ssl.as_ptr()) }
    }
}
