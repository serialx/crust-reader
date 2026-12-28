// SAFETY(unsafe_code): each Buffer has one owner and returns to its original allocation domain.
#![cfg_attr(target_os = "none", no_std)]

use core::ptr::NonNull;

#[cfg(target_os = "none")]
mod device;
#[cfg(target_os = "none")]
use device as body;
#[cfg(not(target_os = "none"))]
pub mod host;
#[cfg(not(target_os = "none"))]
use host as body;

pub use body::{free_bytes, largest_block, InternalHeap};

/// The same domains as the existing application buffer service.
const DEFAULT: u8 = 0;
const PSRAM_ONLY: u8 = 1;

pub struct Buffer {
    data: NonNull<u8>,
    bytes: usize,
    domain: u8,
}

impl Buffer {
    pub fn allocate(domain: u8, bytes: usize) -> Option<Self> {
        if bytes == 0 || !matches!(domain, DEFAULT | PSRAM_ONLY) {
            return None;
        }
        let data = NonNull::new(body::allocate(domain, bytes))?;
        Some(Self {
            data,
            bytes,
            domain,
        })
    }

    /// # Safety
    /// A non-null pointer transfers one live allocation from the same domain and length.
    pub unsafe fn from_raw(data: *mut u8, bytes: usize, domain: u8) -> Option<Self> {
        Some(Self {
            data: NonNull::new(data)?,
            bytes,
            domain,
        })
    }

    pub fn as_ptr(&self) -> *mut u8 {
        self.data.as_ptr()
    }

    pub fn byte_len(&self) -> usize {
        self.bytes
    }
}

impl Drop for Buffer {
    fn drop(&mut self) {
        // SAFETY: constructors transfer exclusive ownership, no other path frees this block.
        unsafe { body::release(self.domain, self.data.as_ptr(), self.bytes) };
    }
}

pub use body::{delay_ms, log_startup, micros, now_ms, yield_task};
pub use crust_sys::log_printf;
