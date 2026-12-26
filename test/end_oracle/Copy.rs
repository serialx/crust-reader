// SAFETY(unsafe_code): The re-entry fixture holds three terminated paths and an exclusive result flag.
use core::ffi::CStr;
include!("loans.rs");

enum Error {
    Io,
    Shortage,
}
type Result<T> = core::result::Result<T, Error>;
include!("size.rs");
