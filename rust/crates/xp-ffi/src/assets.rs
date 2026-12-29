//! Borrowed platform services for asset conversion. No callback retains a row or reenters this module.
use core::{ffi::c_void, slice};
#[cfg(not(crust_shipping))]
use xp_core::assets;
use xp_core::assets::jpeg::{Block as JpegBlock, Config, Converter, Output};

type Block = unsafe extern "C" fn(*mut c_void, i32, i32, i32, i32, i32, *const u8) -> bool;
#[repr(C)]
#[derive(Clone, Copy)]
pub struct JpegServices {
    context: *mut c_void,
    write: unsafe extern "C" fn(*mut c_void, *const u8, usize) -> bool,
    progress: unsafe extern "C" fn(*mut c_void),
    diagnostic: unsafe extern "C" fn(*mut c_void, u32, i32, i32, i32, i32),
    decode: unsafe extern "C" fn(*mut c_void, *mut c_void, Block) -> bool,
}
impl Output for JpegServices {
    fn write(&mut self, bytes: &[u8]) -> bool {
        unsafe { (self.write)(self.context, bytes.as_ptr(), bytes.len()) }
    }
    fn progress(&mut self) {
        unsafe { (self.progress)(self.context) };
    }
    fn diagnostic(&mut self, event: u32, a: i32, b: i32, c: i32, d: i32) {
        unsafe { (self.diagnostic)(self.context, event, a, b, c, d) };
    }
}
struct Decode {
    converter: Converter,
    services: JpegServices,
    failed: bool,
}
unsafe extern "C" fn block(
    raw: *mut c_void,
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    stride: i32,
    pixels: *const u8,
) -> bool {
    let state = unsafe { &mut *raw.cast::<Decode>() };
    if state.failed {
        return false;
    }
    if pixels.is_null() || h < 0 || stride < 0 {
        state.failed = true;
        return false;
    }
    let Some(length) = (h as usize)
        .checked_mul(stride as usize)
        .filter(|n| *n <= isize::MAX as usize)
    else {
        state.failed = true;
        return false;
    };
    let pixels = unsafe { slice::from_raw_parts(pixels, length) };
    state.failed = !state.converter.block(
        JpegBlock {
            x,
            y,
            width: w,
            height: h,
            stride,
            pixels,
        },
        &mut state.services,
    );
    !state.failed
}
#[no_mangle]
pub unsafe extern "C" fn xp_assets_jpeg_bmp(
    sw: i32,
    sh: i32,
    progressive: bool,
    config: *const Config,
    services: *const JpegServices,
) -> bool {
    if config.is_null() || services.is_null() {
        return false;
    }
    // SAFETY: the caller lends both initialized records until decode returns.
    unsafe { jpeg_bmp(sw, sh, progressive, &*config, &*services) }
}

pub(crate) fn jpeg_bmp(
    sw: i32,
    sh: i32,
    progressive: bool,
    config: &Config,
    services: &JpegServices,
) -> bool {
    let mut services = *services;
    let Some(converter) = Converter::new(sw, sh, progressive, *config, &mut services) else {
        return false;
    };
    let mut state = Decode {
        converter,
        services,
        failed: false,
    };
    // SAFETY: the native decoder only borrows state during this synchronous call.
    if !unsafe { (services.decode)(services.context, (&mut state as *mut Decode).cast(), block) }
        || state.failed
    {
        return false;
    }
    state.converter.finish(&mut state.services)
}

#[cfg(not(crust_shipping))]
#[no_mangle]
pub unsafe extern "C" fn xp_assets_screenshot(
    frame: *const u8,
    len: usize,
    width: u32,
    height: u32,
    orientation: u8,
    context: *mut c_void,
    write: unsafe extern "C" fn(*mut c_void, *const u8, usize) -> bool,
) -> u32 {
    if frame.is_null() || len > isize::MAX as usize {
        return 1;
    }
    assets::screenshot(
        unsafe { slice::from_raw_parts(frame, len) },
        width as usize,
        height as usize,
        orientation,
        &mut |bytes| unsafe { write(context, bytes.as_ptr(), bytes.len()) },
    )
}

#[cfg(not(crust_shipping))]
#[no_mangle]
pub unsafe extern "C" fn xp_assets_qr_plan(
    text: *const u8,
    len: usize,
    version: *mut u8,
    payload_len: *mut usize,
) -> usize {
    if text.is_null() || version.is_null() || payload_len.is_null() || len > isize::MAX as usize {
        return 0;
    }
    let (length, v, bytes) = assets::qr_plan(unsafe { slice::from_raw_parts(text, len) });
    unsafe {
        *version = v;
        *payload_len = length;
    }
    bytes
}

#[cfg(not(crust_shipping))]
#[no_mangle]
pub unsafe extern "C" fn xp_assets_qr_bitmap(
    text: *const u8,
    len: usize,
    modules: *mut u8,
    capacity: usize,
    size: *mut u8,
    context: *mut c_void,
    encode: unsafe extern "C" fn(*mut c_void, *const u8, usize, u8, *mut u8) -> bool,
) -> bool {
    if text.is_null() || modules.is_null() || size.is_null() || len > isize::MAX as usize {
        return false;
    }
    unsafe {
        *size = 0;
    }
    let text = unsafe { slice::from_raw_parts(text, len) };
    let (text, version, bytes) = assets::qr_bitmap_plan(text);
    if capacity < bytes {
        return false;
    }
    if !unsafe { encode(context, text.as_ptr(), text.len(), version, modules) } {
        return false;
    }
    unsafe {
        *size = version * 4 + 17;
    }
    true
}

#[cfg(not(crust_shipping))]
#[no_mangle]
pub unsafe extern "C" fn xp_assets_qr_draw(
    modules: *const u8,
    len: usize,
    size: u8,
    x: i32,
    y: i32,
    width: i32,
    height: i32,
    context: *mut c_void,
    draw: unsafe extern "C" fn(*mut c_void, i32, i32, i32),
) {
    if modules.is_null() || len > isize::MAX as usize {
        return;
    }
    assets::qr_rectangles(
        unsafe { slice::from_raw_parts(modules, len) },
        size as i32,
        [x, y, width, height],
        &mut |x, y, px| unsafe { draw(context, x, y, px) },
    );
}

/// Paint borrowed modules into the live framebuffer or a detached sleep band.
#[cfg(not(crust_shipping))]
#[no_mangle]
pub unsafe extern "C" fn xp_assets_qr_band(
    target: *const xp_core::glyph::GlyphTarget,
    modules: *const u8,
    len: usize,
    size: u8,
    x: i32,
    y: i32,
    width: i32,
    height: i32,
) {
    let Some(target) = (unsafe { target.as_ref() }) else {
        return;
    };
    if !target.valid() || target.buffer.is_null() || modules.is_null() || len > isize::MAX as usize
    {
        return;
    }
    let buffer = unsafe { slice::from_raw_parts_mut(target.buffer, target.buffer_len as usize) };
    let mut surface = unsafe { xp_core::glyph::Surface::from_validated(target, buffer) };
    assets::paint_qr(
        &mut surface,
        unsafe { slice::from_raw_parts(modules, len) },
        size,
        [x, y, width, height],
    );
}

use core::cell::UnsafeCell;
use xp_core::assets::image::{self, Services as ImageServices};
struct ImageState(UnsafeCell<image::State>);
// SAFETY: reader entry resets before publishing state.ready through the model lock;
// render skips images until ready. Other access uses the serialized render/cache owner.
unsafe impl Sync for ImageState {}
static IMAGE_STATE: ImageState = ImageState(UnsafeCell::new(image::State::new()));

// All native and Rust page entries use this one serialized cache owner.
#[cfg_attr(not(target_arch = "xtensa"), inline(always))]
pub(crate) unsafe fn render_image(
    path: &[u8],
    config: image::Config,
    services: &mut dyn ImageServices,
) -> u32 {
    (&mut *IMAGE_STATE.0.get()).render(path, config, services)
}
#[cfg(feature = "app-test")]
struct ImageObserver(UnsafeCell<Option<unsafe extern "C" fn(bool)>>);
#[cfg(feature = "app-test")]
// SAFETY: tests register and invoke the observer under the serialized image owner.
unsafe impl Sync for ImageObserver {}
#[cfg(feature = "app-test")]
static IMAGE_OBSERVER: ImageObserver = ImageObserver(UnsafeCell::new(None));
#[cfg(feature = "app-test")]
#[no_mangle]
pub unsafe extern "C" fn xp_epub_test_image_observer(callback: Option<unsafe extern "C" fn(bool)>) {
    *IMAGE_OBSERVER.0.get() = callback;
}

#[no_mangle]
pub unsafe extern "C" fn xp_assets_image_reset(release: bool) {
    let state = unsafe { &mut *IMAGE_STATE.0.get() };
    if release {
        state.release();
    } else {
        state.clear_failures();
    }
    #[cfg(feature = "app-test")]
    if let Some(observe) = unsafe { *IMAGE_OBSERVER.0.get() } {
        unsafe { observe(release) };
    }
}
#[no_mangle]
pub unsafe extern "C" fn xp_assets_image_failed(path: *const u8, len: usize) -> bool {
    if path.is_null() || len > isize::MAX as usize {
        return false;
    }
    unsafe { (&*IMAGE_STATE.0.get()).failed(slice::from_raw_parts(path, len)) }
}

/// # Safety
/// The non-Arduino Epub.cpp extraction oracle lends GifLimitedWriter's
/// remaining budget and its Print output for one synchronous write.
#[cfg(not(crust_shipping))]
#[no_mangle]
pub unsafe extern "C" fn xp_assets_limited_write(
    remaining: Option<&mut usize>,
    data: *const u8,
    len: usize,
    context: *mut c_void,
    write: unsafe extern "C" fn(*mut c_void, *const u8, usize) -> usize,
) -> usize {
    let Some(remaining) = remaining else {
        return 0;
    };
    if len > *remaining || (data.is_null() && len != 0) {
        return 0;
    }
    // SAFETY: the caller owns the input bytes and the disjoint Print sink.
    let written = unsafe { write(context, data, len) };
    *remaining = remaining.wrapping_sub(written);
    written
}

#[cfg(feature = "strip-spike")]
static STRIP_SPIKE: core::sync::atomic::AtomicBool = core::sync::atomic::AtomicBool::new(false);
#[cfg(feature = "strip-spike")]
#[no_mangle]
pub extern "C" fn xp_assets_image_strip_spike(enabled: bool) {
    STRIP_SPIKE.store(enabled, core::sync::atomic::Ordering::Relaxed);
}

/// # Safety
/// Under the render lock, lend exclusive storage until the next null setter.
/// Release/reset does not end the loan. Storage must not alias any renderer target.
#[cfg(feature = "reader-strips")]
#[no_mangle]
pub unsafe extern "C" fn xp_assets_image_read_window(data: *mut u8, len: usize) {
    unsafe { (&mut *IMAGE_STATE.0.get()).set_read_window(data, len) };
}
