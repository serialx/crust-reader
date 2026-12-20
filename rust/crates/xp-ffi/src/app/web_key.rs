//! Web status and book-key installation share the reader's existing NVS
//! lock, secret and atomic key writer. No secret crosses the HTTP boundary.
use super::{abi, app};
use core::{mem::MaybeUninit, ptr};

#[repr(C)]
struct Secret {
    state: *mut crate::hal::secret::Secret,
    services: crate::hal::secret::Services,
}
pub(crate) fn with_secret(
    path: abi::Text,
    action: impl FnOnce(&xp_core::book_io::key::Services, &mut dyn FnMut(*mut u8) -> bool) -> i32,
) -> Option<i32> {
    let leaves = app()?.epub;
    let mut storage = [0usize; 24];
    let platform = storage.as_mut_ptr().cast();
    let mut services = MaybeUninit::<xp_core::book_io::key::Services>::uninit();
    // ReaderOperation in BookKey.h. Only the synchronous closure may use
    // the platform. Close the secret loan before ending the reader context.
    unsafe {
        (leaves.key_platform)(platform, 0, path, services.as_mut_ptr().cast());
        let services = services.assume_init();
        let result = action(&services, &mut |out| {
            let mut secret = MaybeUninit::<Secret>::uninit();
            (leaves.key_platform)(platform, 2, path, secret.as_mut_ptr().cast());
            let secret = secret.assume_init();
            let ok = crate::hal::secret::xp_hal_secret(secret.state, &secret.services, out);
            (leaves.key_platform)(platform, 3, path, ptr::null_mut());
            ok
        });
        (leaves.key_platform)(platform, 1, abi::Text::from_bytes(b""), ptr::null_mut());
        Some(result)
    }
}

pub(crate) fn write(path: abi::Text, key: &[u8], expires: i64) -> i32 {
    with_secret(path, |services, secret| unsafe {
        xp_core::book_io::key::write_with_secret(key, expires, services, secret)
    })
    .unwrap_or(-1)
}
pub(crate) fn load(out: &mut [u8; 32]) -> bool {
    with_secret(abi::Text::from_bytes(b""), |_, secret| {
        i32::from(secret(out.as_mut_ptr()))
    }) == Some(1)
}
