//! OPDS loan of one native HTTP client and its response storage.
use super::{Bytes, Error, Header, Leaves, NativeText, SdkLeaves, Vec};
extern crate alloc;
use alloc::alloc::{alloc, dealloc};
use core::{alloc::Layout, ffi::c_void, ptr::NonNull};

#[repr(C)]
struct Physical {
    init: unsafe extern "C" fn(*mut u8, usize, *mut *const Leaves) -> *mut c_void,
    destroy: unsafe extern "C" fn(*mut c_void),
    challenge: unsafe extern "C" fn(*mut c_void, bool) -> Bytes,
    at: unsafe extern "C" fn(*mut c_void, usize, *mut Bytes, *mut Bytes) -> bool,
    close: unsafe extern "C" fn(*mut c_void),
    file: unsafe extern "C" fn(*mut c_void) -> *mut c_void,
}
extern "C" {
    static XP_OPDS_HTTP: Physical;
}

// Includes the client, one challenge string and the ordered vector descriptor.
// The native side checks the size and alignment before placement construction.
const BLOCK: Layout = Layout::new::<[usize; 128]>();

pub(super) struct Storage {
    allocation: NonNull<u8>,
    client: NonNull<c_void>,
}

impl Storage {
    pub(super) fn new() -> Result<(Self, &'static Leaves), Error> {
        unsafe {
            let allocation = NonNull::new(alloc(BLOCK)).ok_or(Error::Allocation)?;
            let mut leaves = core::ptr::null();
            let client = (XP_OPDS_HTTP.init)(allocation.as_ptr(), BLOCK.size(), &mut leaves);
            let Some(client) = NonNull::new(client) else {
                dealloc(allocation.as_ptr(), BLOCK);
                return Err(Error::Allocation);
            };
            Ok((Self { allocation, client }, &*leaves))
        }
    }

    pub(super) fn raw(&self) -> *mut c_void {
        self.client.as_ptr()
    }

    /// The HalFile of a download, owned by the same block.
    pub(super) fn file(&self) -> *mut c_void {
        unsafe { (XP_OPDS_HTTP.file)(self.raw()) }
    }

    pub(super) fn arm(&mut self) {
        unsafe { (XP_OPDS_HTTP.challenge)(self.raw(), true) };
    }

    pub(super) fn answer(&mut self) -> &[u8] {
        unsafe { (XP_OPDS_HTTP.challenge)(self.raw(), false).slice() }
    }
}

impl Drop for Storage {
    fn drop(&mut self) {
        unsafe {
            (XP_OPDS_HTTP.destroy)(self.raw());
            dealloc(self.allocation.as_ptr(), BLOCK);
        }
    }
}

// A failed begin still constructed the SDK client. Release it after all
// header views expire, including when the sink or a reservation failed.
pub(super) struct Response<'a> {
    pub storage: &'a Storage,
    pub sdk: &'a SdkLeaves,
}

impl<'a> Response<'a> {
    pub(super) unsafe fn acquire(
        storage: &'a mut Storage,
        sdk: &'a SdkLeaves,
        url: NativeText,
    ) -> Result<Self, Error> {
        let opened = (sdk.acquire)(storage.raw(), url);
        let response = Self { storage, sdk };
        if opened {
            Ok(response)
        } else {
            Err(Error::Invalid)
        }
    }

    pub(super) fn headers(&mut self) -> Result<Vec<Header<'_>>, Error> {
        let mut fields = Vec::new();
        let (mut name, mut value) = (Bytes::EMPTY, Bytes::EMPTY);
        unsafe {
            while (XP_OPDS_HTTP.at)(self.storage.raw(), fields.len(), &mut name, &mut value) {
                if fields.len() == 64 {
                    return Err(Error::Invalid);
                }
                fields.try_reserve(1)?;
                fields.push((name.slice(), value.slice()));
            }
        }
        Ok(fields)
    }
}

impl Drop for Response<'_> {
    fn drop(&mut self) {
        unsafe {
            (XP_OPDS_HTTP.close)(self.storage.raw());
            (self.sdk.release)(self.storage.raw());
        }
    }
}
