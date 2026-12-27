// SAFETY(unsafe_code): Calls the recording C++ fixture with scoped file handles and output buffers.
//! Compile the shipping bindings without app-test. Only the types required by
//! the hardware leaves are supplied by this fixture.
extern crate self as xp_core;
extern crate self as xp_ui;

pub mod library {
    pub mod log {
        // The recorder consumes only the CLIX result, as the frozen logger did.
        unsafe extern "C" {
            pub safe fn rejected(code: u8);
        }
    }
    pub mod format {
        pub type Header = [u8; 64];
    }
}
pub mod scene {
    #[repr(C)]
    #[derive(Clone, Copy)]
    pub struct Rect {
        pub x: i16,
        pub y: i16,
        pub w: i16,
        pub h: i16,
    }
}
// DrawGeometry checks the full buffered painter. Here the pixel sink keeps
// the order of the corner samples even outside the viewport.
mod glyph {
    pub struct GlyphTarget {
        pub plane: u8,
        pub buffer: *mut u8,
        pub buffer_len: u32,
    }
    pub struct Surface;
    impl Surface {
        pub fn from_validated(_: &GlyphTarget, _: &mut [u8]) -> Self {
            Surface
        }
        pub fn pixel(&mut self, x: i32, y: i32, ink: bool) {
            // SAFETY: the recording sink receives values only.
            unsafe { super::pixel(x, y, ink) }
        }
        pub fn fill(&mut self, _: i32, _: i32, _: i32, _: i32, _: bool) {
            unreachable!()
        }
    }
}
mod icons {
    pub enum Mode {
        Cover,
    }
    pub fn mask(
        _: &mut crate::glyph::GlyphTarget,
        _: *const u8,
        _: i32,
        _: crate::scene::Rect,
        _: bool,
        _: Mode,
        _: *mut u8,
    ) {
        unreachable!()
    }
}
include!("fixture.rs");
use app::home_platform;

fn probe(rect: scene::Rect, paint: u8) {
    let services = &abi::Resources {
        path_exists: app::exists,
    };
    let file = home_platform::open(services).expect("fixture file");
    let mut bytes = [0; 64];
    let ptr = file.as_ptr();
    // SAFETY: the fixture supplies one owned file and a 64-byte output.
    let size = unsafe { home_platform::header(services, ptr, &mut bytes) };
    let row = &mut bytes[..paint as usize % 65];
    // SAFETY: this exclusive read finishes before close.
    let ok = unsafe { home_platform::row(services, ptr, rect.w as u32, row) };
    // SAFETY: the fixture takes back the file once and records the result.
    unsafe {
        home_platform::close(services, file, paint);
        report(size, ok);
    }
    if let Some(book) = home_platform::book(services, paint, &resources::Text(b"/book\0")) {
        // SAFETY: the fixture allocated this book and takes ownership back once.
        unsafe { release_book(book.as_ptr()) };
    }
    let mut pixel_buffer = [0];
    let target = glyph::GlyphTarget {
        plane: 0,
        buffer: pixel_buffer.as_mut_ptr(),
        buffer_len: 1,
    };
    let (xs, ys, ink) = home_platform::operations::ribbon(rect.x, rect.y, rect.w, rect.h, paint);
    // SAFETY: the sink has its own writable byte and reads the five points synchronously.
    unsafe {
        home_platform::artwork(&target, rect, home_platform::Art::Mask);
        polygon(xs.as_ptr(), ys.as_ptr(), ink);
    }
}

extern "C" {
    fn pixel(x: i32, y: i32, ink: bool);
    fn polygon(xs: *const i32, ys: *const i32, ink: bool);
    fn release_book(book: *mut core::ffi::c_void);
    fn next(rect: &mut scene::Rect, paint: &mut u8) -> bool;
    fn report(size: u64, ok: bool);
}

fn main() {
    let mut rect = scene::Rect {
        x: 0,
        y: 0,
        w: 0,
        h: 0,
    };
    let mut paint = 0;
    // SAFETY: next initializes the two output values synchronously.
    while unsafe { next(&mut rect, &mut paint) } {
        probe(rect, paint);
    }
}
