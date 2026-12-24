//! The picture that quick resume saved before sleep, lent to the panel once after the wake.
//!
//! The glass still shows it, so nothing is refreshed. Only the two memory planes of the panel get
//! it, as the baseline of the first paint.
use super::*;

extern "C" {
    /// Send the installed screen to both planes. `pixels` is the fallback of an interrupted source.
    fn xp_native_screen_seed(pixels: *const u8);
}

/// `pixels` holds the whole picture in panel rows until this returns. False leaves the panel and
/// its source as they are.
#[no_mangle]
unsafe extern "C" fn xp_screen_restore(pixels: *mut u8) -> bool {
    let Some(app) = crate::app::app() else {
        return false;
    };
    let mut rows = Rows {
        owner: pixels.cast(),
        paint: xp_screen_saved_rows,
        popup: None,
        scratch: ptr::null_mut(),
    };
    let Some(mut frame) = Frame::prepare(app, &mut rows, None) else {
        return false;
    };
    let mut source = MaybeUninit::uninit();
    if !frame.install(&mut source, |source| app.epub.source(source)) {
        return false;
    }
    xp_native_screen_seed(pixels);
    // Nothing can draw this picture again, so the first popup lies on white.
    xp_native_source_publish(ptr::null());
    true
}

// Frame checks the band against the panel before it asks for rows.
#[no_mangle]
unsafe extern "C" fn xp_screen_saved_rows(raw: Raw, out: *mut u8, y: i32, rows: i32) -> bool {
    let stride = BandGeometry::current().stride;
    let first = raw.cast::<u8>().add(y as usize * stride);
    ptr::copy_nonoverlapping(first, out, rows as usize * stride);
    true
}
