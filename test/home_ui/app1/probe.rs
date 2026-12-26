// SAFETY(unsafe_code): Calls the recording C++ fixture with scoped file handles and output buffers.
//! Compile the shipping bindings without app-test. Only the types required by
//! the hardware leaves are supplied by this fixture.
extern crate self as xp_core;
extern crate self as xp_ui;

pub mod library {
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
mod abi {
    pub struct Resources;
    pub type BookKind = u8;
    pub const BOOK_REFLOWABLE: u8 = 0;
    pub const BOOK_XTC: u8 = 1;
    #[repr(C)]
    pub struct Text {
        pub data: &'static [u8; 6],
        pub len: usize,
    }
}
mod resources {
    pub struct Text;
    impl Text {
        pub fn wire(&self) -> super::abi::Text {
            super::abi::Text {
                data: b"/book\0",
                len: 5,
            }
        }
    }
}
mod home_platform;

fn probe(rect: scene::Rect, paint: u8) {
    let services = &abi::Resources;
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
    if let Some(book) = home_platform::book(services, paint, &resources::Text) {
        // SAFETY: the fixture allocated this book and takes ownership back once.
        unsafe { release_book(book.as_ptr()) };
    }
    home_platform::mask(services, rect);
    home_platform::draw_ribbon(services, rect, paint);
}

extern "C" {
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
