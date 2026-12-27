// SAFETY(unsafe_code): Borrows native HalFile, renderer and book objects for synchronous calls.
//! Home's native objects stay at their final addresses. The library list also
//! lends a HalFile, but only Home owns one and closes it.
mod cache;
mod operations;
use super::{abi, resources::Text};
use core::{ffi::c_void, ptr::NonNull};
use xp_core::library::format::Header;
use xp_ui::scene::Rect;

use operations::Index;

extern "C" {
    pub(super) static XP_HOME_ICONS: [*const u8; 7];
    fn xp_home_xtc(path: abi::Text) -> *mut c_void;
    fn xp_home_parser(owner: *mut *mut c_void, leaves: *mut *const c_void) -> *mut c_void;
    fn xp_home_release_parser(parser: *mut c_void);
    fn xp_home_index() -> *mut c_void;
    fn xp_home_close(file: *mut c_void);
    fn xp_home_is_open(file: *mut c_void) -> bool;
    fn xp_home_size(file: *mut c_void) -> u64;
    fn xp_home_seek(file: *mut c_void, at: u32) -> bool;
    fn xp_home_read(file: *mut c_void, bytes: *mut u8, len: usize) -> i32;
}

pub(super) enum Art {
    Icon(u8),
    Mask,
    Ribbon(bool),
}

// The validated scene target lends its writable buffer for one resource.
// Like drawPixel, Home writes monochrome bits even on a gray target.
pub(super) unsafe fn artwork(target: *const xp_core::glyph::GlyphTarget, r: Rect, art: Art) {
    use crate::app::icons::{mask, Mode};
    use xp_core::glyph::Surface;
    let mut g = core::ptr::read(target);
    g.plane = 0;
    if let Art::Icon(index) = art {
        if let Some(&bits) = XP_HOME_ICONS.get(usize::from(index)) {
            mask(
                &mut g,
                bits,
                32,
                r,
                true,
                Mode::Cover,
                core::ptr::null_mut(),
            );
        }
        return;
    }
    let bytes = core::slice::from_raw_parts_mut(g.buffer, g.buffer_len as usize);
    let mut surface = Surface::from_validated(&g, bytes);
    if let Art::Ribbon(black) = art {
        ribbon_spans(r, |x, y, w| surface.fill(x, y, w, 1, black));
        return;
    }
    let (x, y) = (i32::from(r.x), i32::from(r.y));
    for dy in 0..18 {
        for dx in 0..18 {
            if (17 - dx) * (17 - dx) + (17 - dy) * (17 - dy) > 17 * 17 {
                for py in [y + dy, y + i32::from(r.h) - 1 - dy] {
                    for px in [x + dx, x + i32::from(r.w) - 1 - dx] {
                        surface.pixel(px, py, (px | py) & 1 == 0);
                    }
                }
            }
        }
    }
}

// Use the lower endpoint and exclude the upper one. The two crossings at a
// shared vertex are both kept, and both ends of each span receive ink.
pub(super) fn ribbon_spans(r: Rect, mut emit: impl FnMut(i32, i32, i32)) {
    let (y, h) = (i32::from(r.y), i32::from(r.h));
    let (xs, ys, _) = operations::ribbon(r.x, r.y, r.w, r.h, 0);
    for row in y + 1..=y + h {
        let mut cross = [0; 5];
        let mut used = 0;
        let mut prior = (xs[4], ys[4]);
        for here in xs.into_iter().zip(ys) {
            if (here.1 < row && prior.1 >= row) || (prior.1 < row && here.1 >= row) {
                cross[used] = here.0 + (row - here.1) * (prior.0 - here.0) / (prior.1 - here.1);
                used += 1;
            }
            prior = here;
        }
        cross[..used].sort_unstable();
        for pair in cross[..used].chunks_exact(2) {
            emit(pair[0], row, pair[1] - pair[0] + 1);
        }
    }
}

pub(super) fn book(
    services: &abi::Resources,
    kind: abi::BookKind,
    path: &Text,
) -> Option<NonNull<c_void>> {
    match kind {
        abi::BOOK_REFLOWABLE => cache::open(services, path),
        // SAFETY: the constructor copies the borrowed path. Book owns the result.
        abi::BOOK_XTC => NonNull::new(unsafe { xp_home_xtc(path.wire()) }),
        _ => None,
    }
}

pub(super) fn parser(
    _services: &abi::Resources,
    owner: &mut *mut c_void,
    leaves: &mut *const c_void,
) -> Option<NonNull<c_void>> {
    // SAFETY: both output slots are exclusive. Xtc owns a successful allocation.
    let parser = unsafe { xp_home_parser(owner, leaves) };
    NonNull::new(parser)
}

/// The caller must drop the inline XTC owner first and release the parser once.
pub(super) unsafe fn release_parser(_services: &abi::Resources, parser: NonNull<c_void>) {
    // SAFETY: the caller gives back the original allocation after dropping the owner.
    unsafe { xp_home_release_parser(parser.as_ptr()) }
}

pub(super) fn open(_services: &abi::Resources) -> Option<NonNull<c_void>> {
    // SAFETY: a non-null file transfers to Library even on a failed card open.
    let file = unsafe { xp_home_index() };
    NonNull::new(file)
}

/// Only the owner may return the file, once, after all reads.
pub(super) unsafe fn close(_services: &abi::Resources, file: NonNull<c_void>, rejection: u8) {
    if rejection != 0 {
        crate::library::log::rejected(rejection);
    }
    // SAFETY: the caller transfers ownership back to the native destructor.
    unsafe { xp_home_close(file.as_ptr()) }
}

struct File(NonNull<c_void>);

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
    let Some(file) = NonNull::new(file) else {
        return 0;
    };
    const _: () = assert!(core::mem::size_of::<Header>() == 64);
    // SAFETY: Header is a padding-free C record of integers with no invalid bits.
    let bytes = unsafe { &mut *core::ptr::from_mut(header).cast() };
    File(file).header(bytes)
}

/// The caller lends a live HalFile exclusively through this read.
pub(super) unsafe fn row(
    _services: &abi::Resources,
    file: *mut c_void,
    at: u32,
    bytes: &mut [u8],
) -> bool {
    let Some(file) = NonNull::new(file) else {
        return false;
    };
    File(file).row(at, bytes)
}
