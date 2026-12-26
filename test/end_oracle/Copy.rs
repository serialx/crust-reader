// SAFETY(unsafe_code): The re-entry fixture holds three terminated paths and an exclusive result flag.
use core::ffi::CStr;
include!("loans.rs");

enum Error {
    Io,
    Shortage,
}
type Result<T> = core::result::Result<T, Error>;
include!("size.rs");

#[no_mangle]
unsafe extern "C" fn copyCover(
    source: *const c_char,
    dest: *const c_char,
    temp: *const c_char,
    shortage: &mut bool,
) -> bool {
    // SAFETY: Reentry.h owns the three C strings throughout this call.
    let result = unsafe {
        publication::copy(
            CStr::from_ptr(source),
            CStr::from_ptr(dest),
            CStr::from_ptr(temp),
        )
    };
    *shortage = matches!(result, Err(Error::Shortage));
    result.is_ok()
}
