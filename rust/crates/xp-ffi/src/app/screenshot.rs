//! The render lock spans the source loan. File scratch must be released before
//! borrowing the feedback frame, which stays installed through both refreshes.
use super::abi::{Resources, Runtime, Screenshot, ScreenshotPixels};
use super::session_log::Output;
use core::{
    ffi::c_void,
    fmt::{self, Write},
};
#[cfg(not(feature = "band-only"))]
use xp_ui::scene::Refresh;

mod rows;

struct Capture<'a> {
    resources: &'a Resources,
    runtime: &'a Runtime,
    bands: bool,
}

fn filename(info: &mut Screenshot, ts: u32, path: &mut [u8]) -> fmt::Result {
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
    // SAFETY: c_char has byte alignment and len covers only initialized title bytes.
    let bytes = unsafe { core::slice::from_raw_parts(title.as_ptr().cast(), len) };
    let title = &bytes[..xp_core::utf8::safe_truncate(bytes)];
    let mut out = Output {
        bytes: path,
        used: 0,
    };
    out.put(b"/screenshots/")?;
    if info.reader_type == 0 || title.is_empty() {
        out.put(b"screenshot-")?;
    } else {
        out.put(title)?;
        out.put(b"/")?;
        out.put(title)?;
        if info.reader_type == 1 && info.spine >= 0 {
            write!(out, "_ch{}", info.spine.wrapping_add(1))?;
        }
        write!(
            out,
            "_p{}_{}pct_",
            info.current_page,
            info.progress_percent.clamp(0, 100)
        )?;
    }
    write!(out, "{ts}.bmp\0")
}

pub(super) fn take(runtime: &Runtime, resources: &Resources, info: &mut Screenshot) {
    let mut path = [0; 256];
    // The historical uc8253 flag reports usesBandPath() on both boards.
    let (geometry, now) = (runtime.display_geometry, runtime.now_ms);
    // SAFETY: both runtime leaves return values under the render lock.
    let (bands, ts) = unsafe { (geometry().uc8253 != 0, now()) };
    if filename(info, ts, &mut path).is_err() {
        return;
    }
    let mut capture = Capture {
        runtime,
        resources,
        bands,
    };
    let context = core::ptr::from_mut(&mut capture).cast();
    // SAFETY: the terminated path and capture stay live through the synchronous visit.
    unsafe { (runtime.screenshot_source)(path.as_ptr(), bands, context, visit) };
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
    feedback(capture, pixels)
}

// The rows of the screen give the border and the picture after it. The file is
// written first, so keep the frame of the border off that stack.
#[cfg(all(
    feature = "display-uc8253",
    target_os = "none",
    not(feature = "app-test")
))]
#[inline(never)]
unsafe fn feedback(capture: &Capture, pixels: &ScreenshotPixels) -> bool {
    if !capture.bands {
        return buffered(capture, pixels);
    }
    let Some(app) = super::app() else {
        return false;
    };
    let runtime = capture.runtime;
    super::scene::shown::flash(
        app,
        pixels.rows.cast(),
        pixels.shown.cast(),
        pixels.border,
        || unsafe { (runtime.delay_ms)(1000) },
    )
}
#[cfg(not(all(
    feature = "display-uc8253",
    target_os = "none",
    not(feature = "app-test")
)))]
unsafe fn feedback(capture: &Capture, pixels: &ScreenshotPixels) -> bool {
    // test/replay_ownership/p34 runs the border over lent rows.
    capture.bands || buffered(capture, pixels)
}

#[cfg(feature = "band-only")]
unsafe fn buffered(_: &Capture, _: &ScreenshotPixels) -> bool {
    false
}
#[cfg(not(feature = "band-only"))]
unsafe fn buffered(capture: &Capture, pixels: &ScreenshotPixels) -> bool {
    let context = core::ptr::from_ref(capture).cast_mut().cast();
    (capture.resources.screenshot_feedback)(pixels.native, context, flash)
}

// The file loan returns our writer pair unchanged. Its scratch holds chunk_rows
// aligned BMP rows, or buffer spans the complete native 1-bpp plane. Each write
// consumes its bytes before the next chunk can repaint the scratch.
unsafe extern "C" fn encode(
    raw: *mut c_void,
    file: *mut c_void,
    chunk_rows: u16,
    strip: *mut u8,
    rotated: *mut u8,
) -> bool {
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

    if chunk_rows == 0 || strip.is_null() || rotated.is_null() || pixels.rows.is_null() {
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
    // SAFETY: File::prepare lends distinct zeroed arrays until encode returns.
    let mut rows = rows::Rows {
        strip: core::slice::from_raw_parts_mut(strip, rows::BAND * usize::from(w / 8)),
        width: w.into(),
        height: h.into(),
        orientation: pixels.orientation,
        cached: None,
    };
    let mut first = 0;
    while first < height {
        let count = chunk_rows.min(height - first);
        let out = core::slice::from_raw_parts_mut(rotated, stride * usize::from(count));
        if !rows.pack(first.into(), stride, out, |band, y, n| {
            (capture.resources.screenshot_paint)(pixels.rows, band.as_mut_ptr(), y as u16, n as u16)
        }) || !write(file, out.as_ptr(), out.len())
        {
            return false;
        }
        first += count;
    }
    true
}

// The border is in the frame buffer. Restore puts the saved BW buffer back
// before the second synchronous refresh.
#[cfg(not(feature = "band-only"))]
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
