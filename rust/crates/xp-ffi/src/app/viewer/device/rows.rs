//! Rust owners of the viewer's blank screen and of its retained image.
//!
//! A live visitor borrows its rows under the render lock, only for the call. Detached rows
//! may outlive the viewer. They return the strip, the image and the owner exactly once.
use super::{
    list::{xp_native_splash_adopt, Operations, Rows, Use},
    physical::{self, GlyphTarget},
};
use core::{
    ffi::c_void,
    mem::size_of,
    ptr::{self, NonNull},
};

type Raw = *mut c_void;

/// One logical band in the default heap.
pub(super) struct Strip(NonNull<u8>);
impl Strip {
    pub(super) unsafe fn new() -> Option<Self> {
        NonNull::new(physical::allocate(physical::stride() * 80)).map(Self)
    }
    pub(super) fn as_ptr(&self) -> *mut u8 {
        self.0.as_ptr()
    }
}
impl Drop for Strip {
    fn drop(&mut self) {
        unsafe { physical::free(self.0.as_ptr()) }
    }
}

/// Move an owner to the default heap. A refusal drops it.
unsafe fn place<T>(value: T) -> Option<NonNull<T>> {
    let owner = NonNull::new(physical::allocate(size_of::<T>()))?.cast::<T>();
    owner.write(value);
    Some(owner)
}
unsafe extern "C" fn retire<T>(raw: Raw) {
    ptr::drop_in_place(raw.cast::<T>());
    physical::free(raw.cast());
}

struct White(Option<Strip>);
static WHITE_ROWS: Operations = Operations {
    band: white_band,
    release: white_release,
    prepare: Some(white_prepare),
    release_pixels: Some(white_release_pixels),
    scratch: None,
    bytes: None,
    all_prepared: false,
};

/// The strip waits for `prepare`, so a capture that is never read costs four bytes.
#[export_name = "xp_viewer_white_replay"]
pub(super) unsafe extern "C" fn white(_: Raw, visit: Use, context: Raw, out: Raw, _: bool) -> bool {
    if !out.is_null() {
        let Some(owner) = place(White(None)) else {
            return false;
        };
        xp_native_splash_adopt(out, owner.as_ptr().cast(), &WHITE_ROWS);
        return true;
    }
    let Some(visit) = visit else {
        return false;
    };
    let mut rows = Rows {
        owner: ptr::null_mut(),
        paint: white_paint,
        popup: None,
        scratch: ptr::null_mut(),
    };
    visit(context, &mut rows);
    true
}
#[export_name = "xp_viewer_white_paint"]
unsafe extern "C" fn white_paint(_: Raw, out: *mut u8, _: i32, count: i32) -> bool {
    ptr::write_bytes(out, 255, physical::stride() * count as usize);
    true
}
#[export_name = "xp_viewer_white_prepare"]
unsafe extern "C" fn white_prepare(raw: Raw) -> bool {
    let page = &mut *raw.cast::<White>();
    if page.0.is_none() {
        page.0 = Strip::new();
        if let Some(strip) = &page.0 {
            ptr::write_bytes(strip.as_ptr(), 255, physical::stride() * 80);
        }
    }
    page.0.is_some()
}
#[export_name = "xp_viewer_white_band"]
unsafe extern "C" fn white_band(raw: Raw, _: i32, _: i32) -> *const u8 {
    let page = &*raw.cast::<White>();
    page.0.as_ref().map_or(ptr::null(), |strip| strip.as_ptr())
}
#[export_name = "xp_viewer_white_release_pixels"]
unsafe extern "C" fn white_release_pixels(raw: Raw) {
    (*raw.cast::<White>()).0 = None;
}
#[export_name = "xp_viewer_white_release"]
unsafe extern "C" fn white_release(raw: Raw) {
    retire::<White>(raw)
}

/// The packed pixels and hint masks of one decoded image.
struct Pixels(Raw);
impl Drop for Pixels {
    fn drop(&mut self) {
        unsafe { physical::release(self.0) }
    }
}
/// Fields drop in this order: first the strip, then the image.
struct Image {
    strip: Option<Strip>,
    pixels: Pixels,
    target: GlyphTarget,
}
#[cfg(target_pointer_width = "32")]
const _: () = assert!(size_of::<White>() == 4 && size_of::<Image>() == 60);

/// The decoded pixels cannot be rebuilt after the viewer, so there is no second preparation.
static IMAGE_ROWS: Operations = Operations {
    band: image_band,
    release: image_release,
    prepare: None,
    release_pixels: None,
    scratch: None,
    bytes: None,
    all_prepared: false,
};

impl Image {
    unsafe fn paint(&self, buffer: *mut u8, first: i32, rows: i32) -> bool {
        let band = GlyphTarget {
            buffer,
            buffer_len: rows as u32 * physical::stride() as u32,
            origin_y: first,
            rows,
            ..self.target
        };
        physical::raster(self.pixels.0, &band)
    }
}

/// Lend or detach an admitted image. This takes `pixels` in every case.
/// Kept out of the caller, whose frame stays below the image decoder.
#[inline(never)]
pub(super) unsafe fn image(pixels: Raw, visit: Use, context: Raw, out: Raw) -> bool {
    let pixels = Pixels(pixels);
    let page = Image {
        strip: None,
        pixels,
        // The orientation is the one of this replay, after the image was decoded.
        target: GlyphTarget {
            buffer: ptr::null_mut(),
            strip: 1,
            ..physical::target()
        },
    };
    if !out.is_null() {
        return detach(page, out);
    }
    let Some(visit) = visit else {
        return false;
    };
    let mut rows = Rows {
        owner: ptr::from_ref(&page).cast_mut().cast(),
        paint: image_paint,
        popup: None,
        scratch: ptr::null_mut(),
    };
    visit(context, &mut rows);
    true
}
unsafe fn detach(page: Image, out: Raw) -> bool {
    let Some(owner) = place(page) else {
        return false;
    };
    let strip = Strip::new();
    if strip.is_none() {
        image_release(owner.as_ptr().cast());
        return false;
    }
    (*owner.as_ptr()).strip = strip;
    xp_native_splash_adopt(out, owner.as_ptr().cast(), &IMAGE_ROWS);
    true
}
#[export_name = "xp_viewer_image_paint"]
unsafe extern "C" fn image_paint(raw: Raw, out: *mut u8, first: i32, count: i32) -> bool {
    (*raw.cast::<Image>()).paint(out, first, count)
}
#[export_name = "xp_viewer_image_band"]
unsafe extern "C" fn image_band(raw: Raw, first: i32, count: i32) -> *const u8 {
    let page = &*raw.cast::<Image>();
    match &page.strip {
        Some(strip) if page.paint(strip.as_ptr(), first, count) => strip.as_ptr(),
        _ => ptr::null(),
    }
}
#[export_name = "xp_viewer_image_release"]
unsafe extern "C" fn image_release(raw: Raw) {
    retire::<Image>(raw)
}
