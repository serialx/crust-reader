//! The render lock spans the source loan. File scratch must be released before
//! borrowing the feedback frame, which stays installed through both refreshes.
use super::abi::{Resources, Runtime, Screenshot, ScreenshotPixels};
use core::ffi::c_void;
use xp_ui::scene::Refresh;

struct Capture<'a> {
    resources: &'a Resources,
    runtime: &'a Runtime,
    bands: bool,
}

fn sanitize(info: &mut Screenshot) {
    // Same byte rules as FsHelpers::sanitizePathComponentForFat32, including
    // incomplete final UTF-8. The snapshot is ours, not the live reader title.
    let title = info.title.as_mut_slice();
    let mut len = 0;
    for c in &mut title[..63] {
        match *c as u8 {
            0 => break,
            1..=32 | b'\\' | b'/' | b':' | b'*' | b'?' | b'"' | b'<' | b'>' | b'|' => {
                *c = b'-' as _
            }
            _ => {}
        }
        len += 1;
    }
    // c_char has byte alignment and len covers only initialized title bytes.
    let bytes = unsafe { core::slice::from_raw_parts(title.as_ptr().cast(), len) };
    title[xp_core::utf8::safe_truncate(bytes)] = 0;
}

pub(super) fn take(runtime: &Runtime, resources: &Resources, info: &mut Screenshot) {
    sanitize(info);
    // The geometry's historical uc8253 field reports usesBandPath() on both boards.
    let bands = unsafe { (runtime.display_geometry)().uc8253 != 0 };
    let mut capture = Capture {
        runtime,
        resources,
        bands,
    };
    unsafe {
        (runtime.screenshot_source)(info, bands, core::ptr::addr_of_mut!(capture).cast(), visit)
    };
}

// The source calls once with its stack-owned pixels and our original Capture.
// Both remain live through encode and flash. Neither callback retains pointers.
unsafe extern "C" fn visit(raw: *mut c_void, pixels: *const ScreenshotPixels) -> bool {
    let capture = &*raw.cast::<Capture>();
    let pixels = &*pixels;
    let mut writer = (capture, pixels);
    if !(capture.resources.screenshot_file)(
        pixels.native,
        core::ptr::addr_of_mut!(writer).cast(),
        encode,
    ) {
        return false;
    }
    (capture.resources.screenshot_feedback)(pixels.native, raw, flash)
}

// The file loan returns our writer pair unchanged. Its scratch holds chunk_rows
// aligned BMP rows, or buffer spans the complete native 1-bpp plane. Each write
// consumes its bytes before the next chunk can repaint the scratch.
unsafe extern "C" fn encode(raw: *mut c_void, file: *mut c_void, chunk_rows: u16) -> bool {
    let &(capture, pixels) = &*raw.cast::<(&Capture, &ScreenshotPixels)>();
    let write = capture.resources.screenshot_write;
    let (w, h) = (pixels.width, pixels.height);
    if !capture.bands {
        if pixels.buffer.is_null() {
            return false;
        }
        let frame = core::slice::from_raw_parts(pixels.buffer, usize::from(w / 8) * usize::from(h));
        return xp_core::assets::screenshot(
            frame,
            w.into(),
            h.into(),
            pixels.orientation,
            &mut |bytes| write(file, bytes.as_ptr(), bytes.len()),
        ) == 0;
    }

    if chunk_rows == 0 {
        return false;
    }
    let (width, height) = match pixels.orientation {
        0 | 2 => (h, w),
        _ => (w, h),
    };
    let stride = usize::from(width).div_ceil(32) * 4;
    let mut header = [0; 70];
    let len = xp_core::gif::bmp::bmp_header(width.into(), height.into(), 1, &mut header);
    if !write(file, header.as_ptr(), len) {
        return false;
    }
    let mut first = 0;
    while first < height {
        let count = chunk_rows.min(height - first);
        let rows = (capture.resources.screenshot_chunk)(file, first, count);
        if rows.is_null() || !write(file, rows, stride * usize::from(count)) {
            return false;
        }
        first += count;
    }
    true
}

// The panel owns frame until this returns. Restore consumes the saved BW
// buffer or replaces the border painter before the second synchronous refresh.
unsafe extern "C" fn flash(raw: *mut c_void, frame: *mut c_void) {
    let capture = &*raw.cast::<Capture>();
    (capture.resources.refresh)(Refresh::Fast as u8);
    (capture.runtime.delay_ms)(1000);
    (capture.resources.screenshot_restore)(frame);
    (capture.resources.refresh)(Refresh::Half as u8);
}

#[cfg(feature = "chapter-test")]
#[no_mangle]
pub unsafe extern "C" fn xp_test_screenshot(
    runtime: &Runtime,
    resources: &Resources,
    info: &mut Screenshot,
) {
    take(runtime, resources, info);
}
