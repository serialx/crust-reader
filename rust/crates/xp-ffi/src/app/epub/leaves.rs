//! Safe calls of the storage and heap services in the C++ tables.
use super::abi::XpEpubLeaves;
use crate::app::{
    abi::{self, Resources},
    resources::{Buffer, Text},
};
use core::mem::MaybeUninit;

impl XpEpubLeaves {
    pub(super) fn remove(&self, path: &Text) -> bool {
        // SAFETY: the service consumes the borrowed, terminated paths before return.
        unsafe { (self.path_remove)(path.wire()) != 0 }
    }

    pub(super) fn remove_tree(&self, path: &Text) -> bool {
        // SAFETY: the service consumes the borrowed, terminated paths before return.
        unsafe { (self.path_remove_tree)(path.wire()) != 0 }
    }

    pub(super) fn rename(&self, from: &Text, to: &Text) -> bool {
        // SAFETY: the service consumes the borrowed, terminated paths before return.
        unsafe { (self.path_rename)(from.wire(), to.wire()) != 0 }
    }

    pub(super) fn make_directory(&self, path: &Text) -> bool {
        // SAFETY: the service consumes the borrowed, terminated paths before return.
        unsafe { (self.path_mkdir)(path.wire()) != 0 }
    }

    pub(super) fn free_heap(&self) -> u32 {
        let mut heap = MaybeUninit::uninit();
        // SAFETY: The service fills every field.
        unsafe {
            (self.heap_snapshot)(heap.as_mut_ptr());
            heap.assume_init().free_bytes
        }
    }
}

impl Resources {
    pub(super) fn exists(&self, path: &Text) -> bool {
        // SAFETY: the service consumes the borrowed, terminated paths before return.
        unsafe { (self.path_exists)(path.wire()) != 0 }
    }
}

/// A zeroed heap buffer that is used as a slice.
pub struct Bytes(Buffer);

impl Bytes {
    pub(super) fn words(&mut self) -> &mut [u16] {
        // SAFETY: the HAL returns word-aligned initialized bytes. All u16 bit patterns are valid.
        unsafe { self.align_to_mut::<u16>().1 }
    }
    pub fn zeroed(
        services: &'static abi::Resources,
        domain: abi::MemoryDomain,
        len: usize,
    ) -> Option<Self> {
        let buffer = Buffer::allocate(services, domain, len)?;
        // SAFETY: The buffer owns `len` bytes until it is dropped.
        unsafe { buffer.as_ptr().write_bytes(0, len) };
        Some(Self(buffer))
    }
}

impl core::ops::Deref for Bytes {
    type Target = [u8];
    fn deref(&self) -> &[u8] {
        // SAFETY: the uniquely owned buffer was zeroed and outlives this borrow.
        unsafe { core::slice::from_raw_parts(self.0.as_ptr(), self.0.len()) }
    }
}

impl core::ops::DerefMut for Bytes {
    fn deref_mut(&mut self) -> &mut [u8] {
        // SAFETY: the uniquely owned buffer was zeroed and outlives this borrow.
        unsafe { core::slice::from_raw_parts_mut(self.0.as_ptr(), self.0.len()) }
    }
}
