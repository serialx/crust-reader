//! The shipping functions that end a shown picture, with only the storage around each record.
#![allow(dead_code)]
use std::{ffi::c_void, ptr};

pub mod xp_ui {
    pub mod scene {
        /// The size of the shipping command matters to the range check. Withdraw.cpp checks it.
        #[repr(C, align(4))]
        pub struct Command([u8; 32]);
    }
}
mod app {
    pub mod scene {
        use crate::xp_ui;
        /* scene */
        pub mod list {
            extern "C" {
                pub fn xp_native_source_forget(owner: *mut core::ffi::c_void);
            }
        }
    }
    pub mod storage {
        /// Two words of a source with memory of the activity around them.
        #[repr(C)]
        pub struct Owner {
            pub before: [usize; 4],
            pub record: core::cell::UnsafeCell<[usize; 16]>,
        }
    }
    pub mod wifi {
        use super::super::*;
        pub struct NativeHost;
        impl NativeHost {
            /* wifi */
        }
        pub fn leave(owner: &super::storage::Owner) {
            NativeHost.forget_presented(owner.record.get().cast());
        }
    }
    pub mod transfer {
        use super::{super::*, scene};
        use std::cell::UnsafeCell;
        #[repr(C)]
        pub struct Frame {
            before: [usize; 4],
            shown: [usize; 16],
        }
        pub struct Transfer {
            pub frame: UnsafeCell<Frame>,
        }
        /* transfer */
        pub unsafe fn leave(owner: &super::storage::Owner) {
            forget(&*ptr::from_ref(owner).cast());
        }
    }
    pub mod details {
        type Record = [usize; 16];
        /* details */
        pub unsafe fn leave(owner: &super::storage::Owner) {
            forget(owner.record.get());
        }
    }
    pub mod home {
        use super::super::*;
        #[repr(C)]
        pub struct Home {
            before: [usize; 4],
            receipt: std::cell::UnsafeCell<[usize; 16]>,
        }
        /* home */
        pub unsafe fn leave(owner: &super::storage::Owner) {
            forget(&*ptr::from_ref(owner).cast());
        }
    }
}

#[no_mangle]
unsafe extern "C" fn leave(screen: u32, owner: *const c_void) {
    let owner = &*owner.cast::<app::storage::Owner>();
    match screen {
        0 => app::wifi::leave(owner),
        1 => app::transfer::leave(owner),
        2 => app::details::leave(owner),
        _ => app::home::leave(owner),
    }
}
