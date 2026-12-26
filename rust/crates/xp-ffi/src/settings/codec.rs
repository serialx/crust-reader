// SAFETY(unsafe_code): The native row borrows a std::string, the hardware leaves borrow byte spans.
extern crate alloc;
use super::{transform, xp_store_decode_base64, xp_store_key, xp_store_log, xp_store_resize_text};
use alloc::vec::Vec;
use core::{ffi::c_void, ptr};

pub(super) enum Destination<'a> {
    Native(*mut c_void),
    Identity(&'a mut Vec<u8>),
}

#[derive(PartialEq)]
pub(super) enum Error {
    Invalid,
    TooLong,
    Memory,
}

/// The native destination must be a live, exclusively borrowed std::string.
/// Its resize may terminate on allocation failure. The Rust destination
/// reports refusal to the caller before any write can replace the identity.
pub(super) unsafe fn decode(
    input: &[u8],
    limit: usize,
    mut destination: Destination<'_>,
) -> Result<(), Error> {
    if input.is_empty() {
        return Err(Error::Invalid);
    }
    let mut n = 0;
    let query = xp_store_decode_base64(ptr::null_mut(), 0, &mut n, input.as_ptr(), input.len());
    if query != 0 && query != -0x002a {
        xp_store_log(1, ptr::null(), query);
        return Err(Error::Invalid);
    }
    if n > limit {
        return Err(Error::TooLong);
    }
    let mut resize = |size| match &mut destination {
        Destination::Native(text) => Ok(xp_store_resize_text(*text, size)),
        Destination::Identity(out) => {
            if size > out.len() {
                out.try_reserve_exact(size - out.len())
                    .map_err(|_| Error::Memory)?;
            }
            out.resize(size, 0);
            Ok(out.as_mut_ptr())
        }
    };
    let buffer = resize(n)?;
    let status = xp_store_decode_base64(buffer, n, &mut n, input.as_ptr(), input.len());
    if status != 0 {
        resize(0)?;
        xp_store_log(2, ptr::null(), status);
        return Err(Error::Invalid);
    }
    let bytes = resize(n)?;
    let key = &*xp_store_key().cast();
    if n != 0 {
        transform(core::slice::from_raw_parts_mut(bytes, n), key);
    }
    Ok(())
}
