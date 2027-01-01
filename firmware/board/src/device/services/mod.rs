//! Endpoints required by the shared application when the corresponding
//! service is absent. No callback retains a pointer, starts an operation,
//! reports a successful transfer, or claims a connected transport.
use core::ffi::{c_char, c_void};

type Handle = *mut c_void;
type ReadOnly = *const c_void;
#[derive(Clone, Copy, Default)]
#[repr(C)]
struct Span {
    data: *const u8,
    len: usize,
}
#[derive(Default)]
#[repr(C)]
struct Header {
    name: Span,
    value: Span,
}
#[derive(Default)]
#[repr(C)]
struct Account {
    user: Span,
    server: Span,
    credentials: bool,
    kind: u8,
}
#[derive(Default)]
#[repr(C)]
struct Heap {
    available: usize,
    largest: usize,
}
#[derive(Default)]
#[repr(C)]
struct Reply {
    received: usize,
    status: i32,
    complete: bool,
    overflow: bool,
}
#[derive(Default)]
#[repr(C)]
struct Fetch {
    status: i32,
    total: usize,
    complete: bool,
    error: Span,
}

macro_rules! unavailable {
    ($($name:ident($($ty:ty),*) $(-> $ret:ty = $value:expr)?;)+)=>{
        $(
            #[unsafe(no_mangle)]
            extern "C" fn $name($(_: $ty),*) $(-> $ret)? { $($value)? }
        )+
    }
}
mod client;
mod http;
pub(super) use http::memory_error;
mod plugin;
pub(super) mod release;
pub(super) mod server;
mod sync_client;
pub(super) mod updates;
