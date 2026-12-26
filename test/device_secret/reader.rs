// SAFETY(unsafe_code): Host stubs borrow the scope and observe clears before Drop returns.
// Host only. Run the actual reader scope and Drop implementations with a
// synthetic record service. Observe clears while the key is still live.
use core::{ffi::c_void, mem::MaybeUninit, ptr};
include!("policy.rs");
extern "C" {
    fn observe(op: u8);
    fn diagnostic(origin: *const u8, message: *const u8);
}
fn record(op: u8) {
    unsafe { observe(op) }
}
mod app_abi {
    #[derive(Clone, Copy)]
    pub struct Text(pub i32);
    impl Text {
        pub fn from_bytes(_: &[u8]) -> Self {
            Self(0)
        }
    }
}
struct Text(u8);
impl Text {
    fn wire(&self) -> app_abi::Text {
        app_abi::Text(self.0.into())
    }
    fn bytes(&self) -> &[u8] {
        core::slice::from_ref(&self.0)
    }
}
struct XpEpubLeaves {
    key_platform: unsafe fn(*mut c_void, u8, app_abi::Text, *mut c_void),
}
mod log {
    use super::*;
    pub fn message(_: &XpEpubLeaves, level: u8, tag: &[u8], text: core::fmt::Arguments) {
        assert!(level == 1 && tag == b"DSEC" && text.as_str() == Some("Device secret unavailable"));
        unsafe { diagnostic(b"DSEC\0".as_ptr(), b"Device secret unavailable\0".as_ptr()) }
    }
    pub fn with_tail(_: &XpEpubLeaves, _: u8, _: &[u8], _: core::fmt::Arguments, _: &[&[u8]]) {
        record(b'!');
    }
}
mod key {
    use super::*;
    pub struct Services(pub i32);
    pub unsafe fn read_with_secret(
        out: *mut u8,
        _: &mut i64,
        service: &Services,
        copy: impl FnOnce(*mut u8) -> bool,
    ) -> i32 {
        record(b'F');
        let mut temporary = [0; 32];
        if service.0 == 0 || !copy(temporary.as_mut_ptr()) {
            return 0;
        }
        assert!(temporary == [21; 32]);
        record(b'H');
        if service.0 == 2 {
            return 0;
        }
        record(b'J');
        out.write_bytes(1, 32);
        if service.0 == 3 {
            -1
        } else {
            32
        }
    }
}
include!("scope.rs");
#[no_mangle]
extern "C" fn reader(mode: i32) -> bool {
    unsafe fn platform(_: *mut c_void, op: u8, path: app_abi::Text, out: *mut c_void) {
        match op {
            0 => {
                record(b'P');
                out.cast::<key::Services>().write(key::Services(path.0));
            }
            1 => record(b'A'),
            _ => legacy(op, out),
        }
    }
    let leaves = XpEpubLeaves {
        key_platform: platform,
    };
    let mut key = Key([1; 32]);
    read_key(&leaves, &Text(mode as u8), &mut key, &mut 0) != 0
}

// The probe has no runtime entry point. Every Rust allocation is unexpected.
struct Deny;
unsafe impl std::alloc::GlobalAlloc for Deny {
    unsafe fn alloc(&self, _: std::alloc::Layout) -> *mut u8 {
        std::process::exit(2)
    }
    unsafe fn dealloc(&self, _: *mut u8, _: std::alloc::Layout) {
        std::process::exit(2)
    }
}
#[global_allocator]
static ALLOCATOR: Deny = Deny;
