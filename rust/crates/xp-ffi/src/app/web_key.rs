//! Web status and book-key installation share the reader's existing NVS
//! lock, secret and atomic key writer. No secret crosses the HTTP boundary.
use super::{abi, app};
use core::{mem::MaybeUninit, ptr};

fn with_platform(
    path: abi::Text,
    action: impl FnOnce(&xp_core::book_io::key::Services) -> i32,
) -> Option<i32> {
    let leaves = app()?.epub;
    let mut storage = [0usize; 24];
    let platform = storage.as_mut_ptr().cast();
    let mut services = MaybeUninit::<xp_core::book_io::key::Services>::uninit();
    // SAFETY: ReaderOperation::Begin initializes services for this scope.
    // The synchronous action returns before ReaderOperation::End.
    unsafe {
        (leaves.key_platform)(platform, 0, path, services.as_mut_ptr().cast());
        let services = services.assume_init();
        let result = action(&services);
        (leaves.key_platform)(platform, 1, abi::Text::from_bytes(b""), ptr::null_mut());
        Some(result)
    }
}

pub(crate) fn write(path: abi::Text, key: &[u8], expires: i64) -> i32 {
    // SAFETY: services remain live and write_with_secret lends a 32-byte output.
    with_platform(path, |services| unsafe {
        xp_core::book_io::key::write_with_secret(key, expires, services, |out| {
            crate::hal::secret::copy(&mut *out.cast(), || {})
        })
    })
    .unwrap_or(-1)
}
pub(crate) fn load(out: &mut [u8; 32]) -> bool {
    with_platform(abi::Text::from_bytes(b""), |_| {
        i32::from(crate::hal::secret::copy(out, || {}))
    }) == Some(1)
}
