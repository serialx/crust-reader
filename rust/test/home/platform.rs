// SAFETY(unsafe_code): The host borrows the original resources for each synchronous callback.
#[path = "../../crates/xp-ffi/src/app/home_platform/operations.rs"]
mod operations;
use super::{abi, resources::Text};
use core::{ffi::c_void, ptr::NonNull};
use xp_core::library::format::Header;
use xp_ui::scene::Rect;

pub(super) fn mask(services: &abi::Resources, rect: Rect) {
    // SAFETY: the host painter receives a value-only mask under the render lock.
    unsafe { (services.home_paint.rounded_mask)(rect, 18, 2) }
}

pub(super) fn draw_ribbon(services: &abi::Resources, rect: Rect, paint: u8) {
    let (xs, ys, ink) = operations::ribbon(rect.x, rect.y, rect.w, rect.h, paint);
    let points: [_; 5] = core::array::from_fn(|i| abi::Point { x: xs[i], y: ys[i] });
    // SAFETY: the fixture consumes all five pairs before returning.
    unsafe { (services.home_paint.polygon_draw)(points.as_ptr(), 5, u8::from(!ink)) }
}

pub(super) fn book(
    services: &abi::Resources,
    kind: abi::BookKind,
    path: &Text,
) -> Option<NonNull<c_void>> {
    // SAFETY: the host receives a terminated path for this call.
    let object = unsafe { (services.home_books.book_open)(kind, path.wire()) };
    NonNull::new(object)
}

pub(super) fn parser(
    services: &abi::Resources,
    owner: &mut *mut c_void,
    leaves: &mut *const c_void,
) -> Option<NonNull<c_void>> {
    // SAFETY: the host fills both exclusive slots on success.
    let parser = unsafe { (services.home_books.xtc_storage)(core::ptr::null_mut(), owner, leaves) };
    NonNull::new(parser)
}

/// The caller must drop the inline XTC owner first and release the parser once.
pub(super) unsafe fn release_parser(services: &abi::Resources, parser: NonNull<c_void>) {
    use core::ptr::null_mut;
    // SAFETY: a non-null parser ends the loan and needs no output slots.
    unsafe { (services.home_books.xtc_storage)(parser.as_ptr(), null_mut(), null_mut()) };
}

pub(super) fn open(services: &abi::Resources) -> Option<NonNull<c_void>> {
    // SAFETY: the host transfers one file to Library.
    let file = unsafe { (services.home_books.library_open)() };
    NonNull::new(file)
}

/// Only the owner may return the file, once, after all reads.
pub(super) unsafe fn close(services: &abi::Resources, file: NonNull<c_void>, rejection: u8) {
    // SAFETY: Library::drop supplies the original handle and validation result.
    unsafe { (services.home_books.library_close)(file.as_ptr(), rejection) }
}
/// The caller lends a live HalFile exclusively through this read.
pub(super) unsafe fn header(
    services: &abi::Resources,
    file: *mut c_void,
    header: &mut Header,
) -> u64 {
    // SAFETY: the fixture writes one header into the exclusive output slot.
    unsafe { (services.home_books.library_count)(file, core::ptr::from_mut(header).cast()) }
}

/// The caller lends a live HalFile exclusively through this read.
pub(super) unsafe fn row(
    services: &abi::Resources,
    file: *mut c_void,
    at: u32,
    bytes: &mut [u8],
) -> bool {
    // SAFETY: the fixture receives the same exclusive file and output extent.
    unsafe { (services.home_books.library_row)(file, at, bytes.as_mut_ptr(), bytes.len()) != 0 }
}
