// SAFETY(unsafe_code): Borrows native HalFile, renderer and book objects for synchronous calls.
//! Home's native objects stay at their final addresses. The library list also
//! lends a HalFile, but only Home owns one and closes it.
mod operations;
use super::{abi, resources::Text};
use core::{ffi::c_void, ptr::NonNull};
use xp_core::library::format::Header;
use xp_ui::scene::Rect;

#[cfg(not(any(test, feature = "app-test")))]
use operations::Index;

#[cfg(not(any(test, feature = "app-test")))]
extern "C" {
    fn xp_home_mask(rect: Rect, radius: u8, color: u8);
    fn xp_home_ribbon(xs: *const i32, ys: *const i32, ink: bool);
    fn xp_home_epub(path: abi::Text) -> *mut c_void;
    fn xp_home_xtc(path: abi::Text) -> *mut c_void;
    fn xp_home_parser(owner: *mut *mut c_void, leaves: *mut *const c_void) -> *mut c_void;
    fn xp_home_release_parser(parser: *mut c_void);
    fn xp_home_index() -> *mut c_void;
    fn xp_home_close(file: *mut c_void);
    fn xp_home_rejected(rejection: u8);
    fn xp_home_is_open(file: *mut c_void) -> bool;
    fn xp_home_size(file: *mut c_void) -> u64;
    fn xp_home_seek(file: *mut c_void, at: u32) -> bool;
    fn xp_home_read(file: *mut c_void, bytes: *mut u8, len: usize) -> i32;
}

pub(super) fn mask(_services: &abi::Resources, rect: Rect) {
    #[cfg(any(test, feature = "app-test"))]
    // SAFETY: the host painter receives a value-only mask under the render lock.
    unsafe {
        (_services.rounded_mask)(rect, 18, 2)
    }
    #[cfg(not(any(test, feature = "app-test")))]
    // SAFETY: the Home painter holds the render lock. Color::LightGray is checked in C++.
    unsafe {
        xp_home_mask(rect, 18, 5)
    }
}

pub(super) fn draw_ribbon(_services: &abi::Resources, rect: Rect, paint: u8) {
    let (xs, ys, ink) = operations::ribbon(rect.x, rect.y, rect.w, rect.h, paint);
    #[cfg(any(test, feature = "app-test"))]
    {
        let points: [_; 5] = core::array::from_fn(|i| abi::Point { x: xs[i], y: ys[i] });
        // SAFETY: the fixture consumes all five pairs before returning.
        unsafe { (_services.polygon_draw)(points.as_ptr(), 5, u8::from(!ink)) }
    }
    #[cfg(not(any(test, feature = "app-test")))]
    // SAFETY: the locked renderer consumes exactly five pairs before returning.
    unsafe {
        xp_home_ribbon(xs.as_ptr(), ys.as_ptr(), ink)
    }
}

pub(super) fn book(
    _services: &abi::Resources,
    kind: abi::BookKind,
    path: &Text,
) -> Option<NonNull<c_void>> {
    #[cfg(any(test, feature = "app-test"))]
    // SAFETY: the host receives a terminated path for this call.
    let object = unsafe { (_services.book_open)(kind, path.wire()) };
    #[cfg(not(any(test, feature = "app-test")))]
    let object = {
        let construct = match kind {
            abi::BOOK_REFLOWABLE => xp_home_epub,
            abi::BOOK_XTC => xp_home_xtc,
            _ => return None,
        };
        // SAFETY: both constructors copy the borrowed path. Book owns the result.
        unsafe { construct(path.wire()) }
    };
    NonNull::new(object)
}

pub(super) fn parser(
    _services: &abi::Resources,
    owner: &mut *mut c_void,
    leaves: &mut *const c_void,
) -> Option<NonNull<c_void>> {
    #[cfg(any(test, feature = "app-test"))]
    // SAFETY: the host fills both exclusive slots on success.
    let parser = unsafe { (_services.xtc_storage)(core::ptr::null_mut(), owner, leaves) };
    #[cfg(not(any(test, feature = "app-test")))]
    // SAFETY: both output slots are exclusive. Xtc owns a successful allocation.
    let parser = unsafe { xp_home_parser(owner, leaves) };
    NonNull::new(parser)
}

/// The caller must drop the inline XTC owner first and release the parser once.
pub(super) unsafe fn release_parser(_services: &abi::Resources, parser: NonNull<c_void>) {
    #[cfg(any(test, feature = "app-test"))]
    {
        use core::ptr::null_mut;
        // SAFETY: a non-null parser ends the loan and needs no output slots.
        unsafe { (_services.xtc_storage)(parser.as_ptr(), null_mut(), null_mut()) };
    }
    #[cfg(not(any(test, feature = "app-test")))]
    // SAFETY: the caller gives back the original allocation after dropping the owner.
    unsafe {
        xp_home_release_parser(parser.as_ptr())
    }
}

pub(super) fn open(_services: &abi::Resources) -> Option<NonNull<c_void>> {
    #[cfg(any(test, feature = "app-test"))]
    // SAFETY: the host transfers one file to Library.
    let file = unsafe { (_services.library_open)() };
    #[cfg(not(any(test, feature = "app-test")))]
    // SAFETY: a non-null file transfers to Library even on a failed card open.
    let file = unsafe { xp_home_index() };
    NonNull::new(file)
}

/// Only the owner may return the file, once, after all reads.
pub(super) unsafe fn close(_services: &abi::Resources, file: NonNull<c_void>, rejection: u8) {
    #[cfg(any(test, feature = "app-test"))]
    // SAFETY: Library::drop supplies the original handle and validation result.
    unsafe {
        (_services.library_close)(file.as_ptr(), rejection)
    }
    #[cfg(not(any(test, feature = "app-test")))]
    {
        if rejection != 0 {
            // SAFETY: this is the nonzero result from CLIX validation.
            unsafe { xp_home_rejected(rejection) }
        }
        // SAFETY: the caller transfers ownership back to the native destructor.
        unsafe { xp_home_close(file.as_ptr()) }
    }
}

#[cfg(not(any(test, feature = "app-test")))]
struct File(NonNull<c_void>);

#[cfg(not(any(test, feature = "app-test")))]
impl Index for File {
    fn is_open(&mut self) -> bool {
        // SAFETY: File is constructed only for the duration of a live HalFile loan.
        unsafe { xp_home_is_open(self.0.as_ptr()) }
    }
    fn size(&mut self) -> u64 {
        // SAFETY: the header read succeeded on this same loan.
        unsafe { xp_home_size(self.0.as_ptr()) }
    }
    fn seek(&mut self, at: u32) -> bool {
        // SAFETY: the loan is exclusive for the seek and read.
        unsafe { xp_home_seek(self.0.as_ptr(), at) }
    }
    fn read(&mut self, bytes: &mut [u8]) -> i32 {
        // SAFETY: HalFile writes at most the supplied extent and retains nothing.
        unsafe { xp_home_read(self.0.as_ptr(), bytes.as_mut_ptr(), bytes.len()) }
    }
}

/// The caller lends a live HalFile exclusively through this read.
pub(super) unsafe fn header(
    _services: &abi::Resources,
    file: *mut c_void,
    header: &mut Header,
) -> u64 {
    #[cfg(any(test, feature = "app-test"))]
    // SAFETY: the fixture writes one header into the exclusive output slot.
    unsafe {
        (_services.library_count)(file, core::ptr::from_mut(header).cast())
    }
    #[cfg(not(any(test, feature = "app-test")))]
    {
        let Some(file) = NonNull::new(file) else {
            return 0;
        };
        const _: () = assert!(core::mem::size_of::<Header>() == 64);
        // SAFETY: Header is a padding-free C record of integers with no invalid bits.
        let bytes = unsafe { &mut *core::ptr::from_mut(header).cast() };
        File(file).header(bytes)
    }
}

/// The caller lends a live HalFile exclusively through this read.
pub(super) unsafe fn row(
    _services: &abi::Resources,
    file: *mut c_void,
    at: u32,
    bytes: &mut [u8],
) -> bool {
    #[cfg(any(test, feature = "app-test"))]
    // SAFETY: the fixture receives the same exclusive file and output extent.
    unsafe {
        (_services.library_row)(file, at, bytes.as_mut_ptr(), bytes.len()) != 0
    }
    #[cfg(not(any(test, feature = "app-test")))]
    {
        let Some(file) = NonNull::new(file) else {
            return false;
        };
        File(file).row(at, bytes)
    }
}
