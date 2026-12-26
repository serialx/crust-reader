// SAFETY(unsafe_code): Native resource tables lend byte spans and the application allocator returns raw storage.
//! Scratch is returned to the default heap before painting the packed bitmap.
use super::{abi, resources::Buffer};
use xp_core::assets::qr::Version;

unsafe extern "C" {
    safe fn xp_qr_bitmap_failure(bytes: usize);
    safe fn xp_qr_scratch_failure(bytes: usize);
}

#[inline(never)]
unsafe fn encode(
    services: &'static abi::Resources,
    payload: &[u8],
    version: u8,
    bitmap: *mut u8,
    bytes: usize,
) -> bool {
    if bitmap.is_null() {
        xp_qr_bitmap_failure(bytes);
        return false;
    }
    let Some(code) = Version::new(version) else {
        return false;
    };
    if bytes < code.bitmap() {
        return false;
    }
    let len = code.scratch();
    let Some(work) = Buffer::allocate(services, abi::MEMORY_DEFAULT, len) else {
        xp_qr_scratch_failure(len);
        return false;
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
    code.encode(payload, output, scratch).is_some()
}

pub(super) fn fill(
    services: &'static abi::Resources,
    payload: &[u8],
    version: u8,
    bitmap: Option<&mut Buffer>,
    bytes: usize,
) -> bool {
    let ptr = match bitmap {
        Some(bits) if bits.len() >= bytes => bits.as_ptr(),
        Some(_) => return false,
        None => core::ptr::null_mut(),
    };
    // SAFETY: checked the exclusive buffer extent above. Null denotes allocation failure.
    unsafe { encode(services, payload, version, ptr, bytes) }
}

/// Compatibility for the C++ catalog and reader table initializers.
///
/// # Safety
/// Text is readable for length bytes. Bitmap is null or exclusively writable
/// for bytes, disjoint from text. Both loans end on return.
#[no_mangle]
pub unsafe extern "C" fn xp_qr_encode(
    text: *const u8,
    length: usize,
    version: u8,
    bitmap: *mut u8,
    bytes: usize,
) -> bool {
    let Some(app) = super::app() else {
        return false;
    };
    let payload = if length == 0 {
        &[]
    } else if text.is_null() {
        return false;
    } else {
        // SAFETY: the two legacy callers pass a borrowed payload of this length.
        unsafe { core::slice::from_raw_parts(text, length) }
    };
    // SAFETY: caller lends bytes of exclusive storage or a null bitmap.
    unsafe { encode(app.resources, payload, version, bitmap, bytes) }
}
