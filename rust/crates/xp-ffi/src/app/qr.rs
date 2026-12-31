// SAFETY(unsafe_code): Native resource tables lend byte spans and the application allocator returns raw storage.
//! Scratch is returned to the default heap before painting the packed bitmap.
use super::{abi, resources::Buffer};
use xp_core::assets::qr::Version;

unsafe extern "C" {
    safe fn xp_qr_bitmap_failure(bytes: usize);
    safe fn xp_qr_scratch_failure(bytes: usize);
}

#[inline(never)]
pub(super) fn fill(
    services: &'static abi::Resources,
    payload: &[u8],
    version: u8,
    bitmap: Option<&mut Buffer>,
    bytes: usize,
) -> bool {
    encode(
        services,
        payload,
        version,
        bitmap,
        bytes,
        xp_qr_bitmap_failure,
        xp_qr_scratch_failure,
    )
    .is_some()
}

// Both the native boundary and the isolated adapter use this exact encoder. Inline
// the error policy so there is only one frame above the grid on the device.
#[inline(always)]
pub(super) fn encode<'a>(
    services: &'static abi::Resources,
    payload: &[u8],
    version: u8,
    bitmap: Option<&'a mut Buffer>,
    bytes: usize,
    missing_bitmap: extern "C" fn(usize),
    missing_scratch: extern "C" fn(usize),
) -> Option<&'a [u8]> {
    let Some(bitmap) = bitmap else {
        missing_bitmap(bytes);
        return None;
    };
    let code = Version::new(version)?;
    if bitmap.len() < bytes || bytes < code.bitmap() {
        return None;
    }
    let bitmap = bitmap.as_ptr();
    let len = code.scratch();
    let Some(work) = Buffer::allocate(services, abi::MEMORY_DEFAULT, len) else {
        missing_scratch(len);
        return None;
    };
    // SAFETY: callers lend exclusive bitmap storage for bytes. The new scratch
    // allocation is disjoint, and both ranges are initialized before borrowing.
    let (output, scratch) = unsafe {
        bitmap.write_bytes(0, code.bitmap());
        work.as_ptr().write_bytes(0, len);
        (
            core::slice::from_raw_parts_mut(bitmap, code.bitmap()),
            core::slice::from_raw_parts_mut(work.as_ptr(), len),
        )
    };
    code.encode(payload, output, scratch)?;
    Some(output)
}

/// Lend only initialized modules. The caller owns the bitmap through painting.
#[inline(always)]
pub(super) fn grid<'a>(
    services: &'static abi::Resources,
    payload: &[u8],
    version: u8,
    mut bitmap: Option<&'a mut Buffer>,
    bytes: usize,
) -> Option<&'a [u8]> {
    if !fill(services, payload, version, bitmap.as_deref_mut(), bytes) {
        return None;
    }
    let bitmap = bitmap?;
    let side = usize::from(version) * 4 + 17;
    // SAFETY: fill succeeded for this version and initialized its packed
    // square. The exclusive loan of the bitmap stays live for the result.
    Some(unsafe { core::slice::from_raw_parts(bitmap.as_ptr(), (side * side).div_ceil(8)) })
}
