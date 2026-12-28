#![forbid(unsafe_code)]
//! Read-only projection for the suffix of settings.json. The radio keeps its
//! native address and remains responsible for interpreting and editing it.
use core::sync::atomic::{AtomicU32, AtomicU8, Ordering::Relaxed};

#[repr(transparent)]
pub struct Byte(AtomicU8);
impl Byte {
    pub fn get(&self) -> u8 {
        self.0.load(Relaxed)
    }
}

#[repr(transparent)]
pub struct Name<const N: usize>([Byte; N]);
impl<const N: usize> Name<N> {
    pub fn copy_into<'a>(&self, out: &'a mut [u8; N]) -> &'a [u8] {
        for (i, b) in self.0.iter().enumerate() {
            let value = b.get();
            if value == 0 {
                return &out[..i];
            }
            out[i] = value;
        }
        out
    }
}

#[repr(C)]
pub struct Remote {
    pub addr: Name<18>,
    pub count: Byte,
    bindings: [AtomicU32; 8],
}

impl Remote {
    pub fn bindings(&self) -> impl Iterator<Item = u32> + '_ {
        self.bindings
            .iter()
            .take(self.count.get().into())
            .map(|binding| binding.load(Relaxed))
    }
}

#[repr(C)]
pub struct Radio {
    pub enabled: Byte,
    pub pick: Byte,
    pub peer_addr: Name<18>,
    pub peer_name: Name<32>,
    pub prev_key_usage: Byte,
    pub next_key_usage: Byte,
    pub remotes: [Remote; 4],
    pub remote_count: Byte,
}

const _: () = {
    assert!(size_of::<Radio>() == super::values::at::ble.len());
    assert!(core::mem::offset_of!(Radio, remotes) == 56);
    assert!(core::mem::offset_of!(Radio, remote_count) == 264);
    assert!(size_of::<Remote>() == 52);
    assert!(core::mem::offset_of!(Remote, bindings) == 20);
};
