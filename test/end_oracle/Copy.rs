// SAFETY(unsafe_code): The re-entry fixture holds three terminated paths and an exclusive result flag.
use core::ffi::CStr;
include!("loans.rs");

enum Error {
    Io,
    Shortage,
}
type Result<T> = core::result::Result<T, Error>;
include!("size.rs");

// The fixture passes the complete "in", "out" and "tmp" arrays including NUL.
#[no_mangle]
extern "C" fn copyCover(
    source: &[u8; 3],
    dest: &[u8; 4],
    temp: &[u8; 4],
    shortage: &mut bool,
) -> bool {
    let result = publication::copy(
        CStr::from_bytes_with_nul(source).unwrap(),
        CStr::from_bytes_with_nul(dest).unwrap(),
        CStr::from_bytes_with_nul(temp).unwrap(),
    );
    *shortage = matches!(result, Err(Error::Shortage));
    result.is_ok()
}
