//! The shipping scene/kept.rs with one owner whose only operand is the number that it paints.
#![allow(dead_code)]

extern crate layer as _;

/// Kept.cpp can refuse each allocation.
struct Refusable;
unsafe impl std::alloc::GlobalAlloc for Refusable {
    unsafe fn alloc(&self, layout: std::alloc::Layout) -> *mut u8 {
        extern "C" {
            fn permit() -> bool;
        }
        if permit() {
            std::alloc::System.alloc(layout)
        } else {
            std::ptr::null_mut()
        }
    }
    unsafe fn dealloc(&self, p: *mut u8, layout: std::alloc::Layout) {
        std::alloc::System.dealloc(p, layout)
    }
}
#[global_allocator]
static HEAP: Refusable = Refusable;

mod app {
    pub mod scene {
        pub mod list {
            type Raw = *mut core::ffi::c_void;
            pub(in crate::app) type Rows = core::ffi::c_void;
            include!(concat!(env!("WORK"), "/types.rs"));
        }
        #[path = "/kept.rs"]
        pub mod kept;
    }
    mod owner {
        use super::scene::{
            kept::{self, Head, Kept, Operations},
            list::Use,
        };
        use core::ffi::c_void;
        type Raw = *mut c_void;

        extern "C" {
            fn taken();
            fn gone(number: u32);
            fn lend(number: u32, visit: Use, context: Raw, out: Raw) -> bool;
        }
        struct Number(u32);
        impl Drop for Number {
            fn drop(&mut self) {
                unsafe { gone(self.0) }
            }
        }
        unsafe extern "C" fn rows(head: *mut Head, visit: Use, context: Raw, out: Raw, _: bool) -> bool {
            let number = kept::value::<Number>(head);
            // The visitor may replace this screen. The reference of the visit keeps the operand.
            let ok = lend(number.0, visit, context, out);
            assert_ne!(number.0, 0);
            ok
        }
        unsafe extern "C" fn destroy(head: *mut Head) {
            kept::destroy::<Number>(head)
        }
        static OPERATIONS: Operations = Operations { rows, destroy };
        type Handle = Kept<Number>;

        #[no_mangle]
        unsafe extern "C" fn rust_open(number: u32) -> *mut Handle {
            Kept::allocate(&OPERATIONS, || {
                taken();
                Number(number)
            })
            .map_or(core::ptr::null_mut(), |k| Box::into_raw(Box::new(k)))
        }
        #[no_mangle]
        unsafe extern "C" fn rust_source(handle: &Handle) -> *const c_void {
            handle.source()
        }
        /// Hand over a second reference, or none after a refusal.
        #[no_mangle]
        unsafe extern "C" fn rust_keep(handle: Option<&Handle>) {
            kept::keep(handle.cloned())
        }
        #[no_mangle]
        unsafe extern "C" fn rust_release(handle: &Handle) -> bool {
            handle.release()
        }
        #[no_mangle]
        unsafe extern "C" fn rust_close(handle: *mut Handle) {
            drop(Box::from_raw(handle))
        }
    }
}
