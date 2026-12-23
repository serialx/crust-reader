// The firmware module tree the shipping browser files expect, with host
// stand-ins only for leaves that carry no credential decision: text
// storage, the shell's status line, the radio pump and the store write.
// requests.rs, shell/transfer.rs and shell/physical.rs compile unchanged.
// Font updates share transfer.rs but must never run during an OPDS request.
mod updates {
    pub(super) struct Screen {
        pub(super) cancel: core::cell::Cell<bool>,
    }
    impl Screen {
        pub(super) unsafe fn pump(&self, _: u32, _: u32) {
            unreachable!("font update progress in OPDS fixture")
        }
    }
}

pub mod resources {
    use std::alloc::{GlobalAlloc, Layout, System};
    // app::resources::Text in System memory, outside the meter: the old
    // fixture lent the server strings without copies. The shell meters the
    // two status copies separately so the retry sweep can deny either.
    pub struct Text {
        ptr: *mut u8,
        len: usize,
    }
    impl Default for Text {
        fn default() -> Self {
            Self {
                ptr: core::ptr::null_mut(),
                len: 0,
            }
        }
    }
    impl Drop for Text {
        fn drop(&mut self) {
            self.release();
        }
    }
    impl Text {
        fn release(&mut self) {
            if !self.ptr.is_null() {
                unsafe { System.dealloc(self.ptr, Layout::array::<u8>(self.len + 1).unwrap()) };
            }
            self.ptr = core::ptr::null_mut();
            self.len = 0;
        }
        pub fn copy(s: &[u8]) -> Result<Self, ()> {
            let mut t = Self::default();
            t.assign(s)?;
            Ok(t)
        }
        pub fn assign(&mut self, s: &[u8]) -> Result<(), ()> {
            self.release();
            if s.is_empty() {
                return Ok(());
            }
            let p = unsafe { System.alloc(Layout::array::<u8>(s.len() + 1).unwrap()) };
            assert!(!p.is_null());
            unsafe {
                core::ptr::copy_nonoverlapping(s.as_ptr(), p, s.len());
                *p.add(s.len()) = 0;
            }
            self.ptr = p;
            self.len = s.len();
            Ok(())
        }
        pub fn bytes(&self) -> &[u8] {
            if self.ptr.is_null() {
                return b"";
            }
            unsafe { core::slice::from_raw_parts(self.ptr, self.len) }
        }
        pub fn is_empty(&self) -> bool {
            self.len == 0
        }
        pub fn as_ptr(&self) -> *const u8 {
            if self.ptr.is_null() {
                b"\0".as_ptr()
            } else {
                self.ptr
            }
        }
    }
}

pub mod epub {
    pub mod manual_sync {
        use crate::http_transfer::abi::Leaves;
        extern "C" {
            // httptransfer::leaves() of Oracle.cpp, the same table the
            // native downloader and the catalog client use.
            fn harnessLeaves() -> *const Leaves;
        }
        pub struct Physical {
            pub http: unsafe extern "C" fn() -> *const Leaves,
        }
        pub static XP_READER_SYNC: Physical = Physical {
            http: harnessLeaves,
        };
    }
}

#[path = "catalog.rs"]
pub mod catalog;
