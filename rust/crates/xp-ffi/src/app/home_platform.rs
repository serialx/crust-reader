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
    // SAFETY: the Home painter holds the render lock. Color::LightGray is checked in C++.
    unsafe {
        #[cfg(any(test, feature = "app-test"))]
        (_services.rounded_mask)(rect, 18, 2);
        #[cfg(not(any(test, feature = "app-test")))]
        xp_home_mask(rect, 18, 5);
    }
}

pub(super) fn draw_ribbon(_services: &abi::Resources, rect: Rect, paint: u8) {
    let (xs, ys, ink) = operations::ribbon(rect.x, rect.y, rect.w, rect.h, paint);
    // SAFETY: the locked renderer consumes exactly five pairs before returning.
    unsafe {
        #[cfg(any(test, feature = "app-test"))]
        {
            let points: [_; 5] = core::array::from_fn(|i| abi::Point { x: xs[i], y: ys[i] });
            (_services.polygon_draw)(points.as_ptr(), 5, u8::from(!ink));
        }
        #[cfg(not(any(test, feature = "app-test")))]
        xp_home_ribbon(xs.as_ptr(), ys.as_ptr(), ink);
    }
}

pub(super) fn book(
    _services: &abi::Resources,
    kind: abi::BookKind,
    path: &Text,
) -> Option<NonNull<c_void>> {
    // SAFETY: both constructors copy the borrowed path. Book owns the result.
    NonNull::new(unsafe {
        #[cfg(any(test, feature = "app-test"))]
        {
            (_services.book_open)(kind, path.wire())
        }
        #[cfg(not(any(test, feature = "app-test")))]
        match kind {
            abi::BOOK_REFLOWABLE => xp_home_epub(path.wire()),
            abi::BOOK_XTC => xp_home_xtc(path.wire()),
            _ => return None,
        }
    })
}

pub(super) fn parser(
    _services: &abi::Resources,
    owner: &mut *mut c_void,
    leaves: &mut *const c_void,
) -> Option<NonNull<c_void>> {
    // SAFETY: both output slots are exclusive. Xtc owns a successful allocation.
    NonNull::new(unsafe {
        #[cfg(any(test, feature = "app-test"))]
        {
            (_services.xtc_storage)(core::ptr::null_mut(), owner, leaves)
        }
        #[cfg(not(any(test, feature = "app-test")))]
        {
            xp_home_parser(owner, leaves)
        }
    })
}

/// The caller must drop the inline XTC owner first and release the parser once.
pub(super) unsafe fn release_parser(_services: &abi::Resources, parser: NonNull<c_void>) {
    // SAFETY: the caller gives back the original allocation after dropping the owner.
    unsafe {
        #[cfg(any(test, feature = "app-test"))]
        (_services.xtc_storage)(
            parser.as_ptr(),
            core::ptr::null_mut(),
            core::ptr::null_mut(),
        );
        #[cfg(not(any(test, feature = "app-test")))]
        xp_home_release_parser(parser.as_ptr());
    }
}

pub(super) fn open(_services: &abi::Resources) -> Option<NonNull<c_void>> {
    // SAFETY: a non-null file transfers to Library, including when the card open failed.
    NonNull::new(unsafe {
        #[cfg(any(test, feature = "app-test"))]
        {
            (_services.library_open)()
        }
        #[cfg(not(any(test, feature = "app-test")))]
        {
            xp_home_index()
        }
    })
}

/// Only the owner may return the file, once, after all reads.
pub(super) unsafe fn close(_services: &abi::Resources, file: NonNull<c_void>, rejection: u8) {
    // SAFETY: Library::drop supplies the original handle and validation result.
    unsafe {
        #[cfg(any(test, feature = "app-test"))]
        (_services.library_close)(file.as_ptr(), rejection);
        #[cfg(not(any(test, feature = "app-test")))]
        {
            if rejection != 0 {
                xp_home_rejected(rejection);
            }
            xp_home_close(file.as_ptr());
        }
    }
}

#[cfg(not(any(test, feature = "app-test")))]
struct File(*mut c_void);

#[cfg(not(any(test, feature = "app-test")))]
impl Index for File {
    fn is_open(&mut self) -> bool {
        // SAFETY: File is constructed only for the duration of a live HalFile loan.
        unsafe { xp_home_is_open(self.0) }
    }
    fn size(&mut self) -> u64 {
        // SAFETY: the header read succeeded on this same loan.
        unsafe { xp_home_size(self.0) }
    }
    fn seek(&mut self, at: u32) -> bool {
        // SAFETY: the loan is exclusive for the seek and read.
        unsafe { xp_home_seek(self.0, at) }
    }
    fn read(&mut self, bytes: &mut [u8]) -> i32 {
        // SAFETY: HalFile writes at most the supplied extent and retains nothing.
        unsafe { xp_home_read(self.0, bytes.as_mut_ptr(), bytes.len()) }
    }
}

/// The caller lends a live HalFile exclusively through this read.
pub(super) unsafe fn header(
    _services: &abi::Resources,
    file: *mut c_void,
    header: &mut Header,
) -> u64 {
    // SAFETY: Header is a padding-free C record of integer fields. All bit patterns are valid.
    unsafe {
        #[cfg(any(test, feature = "app-test"))]
        {
            (_services.library_count)(file, core::ptr::from_mut(header).cast())
        }
        #[cfg(not(any(test, feature = "app-test")))]
        {
            const _: () = assert!(core::mem::size_of::<Header>() == 64);
            File(file).header(&mut *core::ptr::from_mut(header).cast())
        }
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
    File(file).row(at, bytes)
}
