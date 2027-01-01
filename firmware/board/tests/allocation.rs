//! Fail exactly one actual reserve on the calling thread. Other tests,
//! and allocations inside the test runner, keep their usual allocator.
use crust_board::http::{Buffer, Error, Request};
use std::{
    alloc::{GlobalAlloc, Layout, System},
    cell::Cell,
};
struct OneShot;
thread_local! {
    static REJECT:Cell<bool>=const {Cell::new(false)};
}
// SAFETY: each successful operation is forwarded to System unchanged.
unsafe impl GlobalAlloc for OneShot {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        if REJECT.with(|b| b.replace(false)) {
            std::ptr::null_mut()
        } else {
            unsafe { System.alloc(layout) }
        }
    }
    unsafe fn dealloc(&self, p: *mut u8, layout: Layout) {
        unsafe { System.dealloc(p, layout) }
    }
}
#[global_allocator]
static HEAP: OneShot = OneShot;
#[test]
fn reserve_failure_is_memory_and_does_not_poison_the_next_request() {
    let mut request = Request::default();
    REJECT.with(|b| b.set(true));
    assert_eq!(request.begin(b"http://localhost/"), Err(Error::Memory));
    request.begin(b"http://localhost/").unwrap();
    let mut field = Buffer::default();
    REJECT.with(|b| b.set(true));
    assert_eq!(field.field(b"Accept", b"text/xml"), Err(Error::Memory));
    assert!(field.bytes().is_empty());
    field.field(b"Accept", b"text/xml").unwrap();
}
