//! The chapter parser and details screen borrow the reader's codecs. These
//! files use ordinary storage opens and JPEGDEC's unbuffered stream.
use super::{
    decode::{self, Decode, Format},
    *,
};
use xp_core::image::Config as Options;

fn file() -> File {
    File {
        storage: FileStorage {
            words: [MaybeUninit::uninit(); if size_of::<usize>() == 4 { 3 } else { 8 }],
        },
        pinned: PhantomPinned,
    }
}

fn with_picture<R>(
    image: Image,
    target: Option<&Target>,
    cache: *const u8,
    format: Format,
    run: impl FnOnce(&mut Decode<'_, '_>) -> R,
) -> R {
    let mut input = core::pin::pin!(file());
    let mut output = core::pin::pin!(file());
    let mut source = Physical {
        target,
        image,
        file: input.as_mut(),
        cache,
        initialized: true,
        shortage: false,
        retry_shortage: false,
        dither_images: false,
        write_cache: true,
    };
    source.scalar(FileOp::Init, 0);
    let mut decoder = Decode::new(&mut source, output.as_mut(), format);
    decoder.viewer = true;
    decoder.ordinary_file = true;
    run(&mut decoder)
}

fn format(kind: u8) -> Option<Format> {
    match kind {
        0 => Some(Format::Png),
        1 => Some(Format::Jpeg),
        2 => Some(Format::Gif),
        _ => None,
    }
}

// SAFETY: the native adapter supplies a terminated path and distinct writable
// dimensions for the duration of the call. A failed probe leaves both intact.
#[no_mangle]
unsafe extern "C" fn xp_picture_dimensions(
    path: *const u8,
    len: usize,
    kind: u8,
    width: &mut i16,
    height: &mut i16,
) -> bool {
    let Some(format) = format(kind) else {
        return false;
    };
    let image = Image {
        path,
        source: ptr::null(),
        path_len: len,
        source_len: 0,
        x: 0,
        y: 0,
        width: 0,
        height: 0,
    };
    with_picture(image, None, c"".as_ptr().cast(), format, |decoder| {
        let (mut w, mut h) = (0, 0);
        if !decode::probe_context(decoder, format, &mut w, &mut h) {
            return false;
        }
        *width = w as i16;
        *height = h as i16;
        true
    })
}

// SAFETY: both paths are terminated, and the renderer lends the selected
// plane exclusively until the synchronous decode and file teardown finish.
#[no_mangle]
unsafe extern "C" fn xp_picture_render(
    path: *const u8,
    len: usize,
    cache: *const u8,
    target: &Target,
    config: &Options,
    written: &mut bool,
) -> bool {
    *written = false;
    let Some(format) = format(config.kind) else {
        return false;
    };
    let image = Image {
        path,
        path_len: len,
        source: ptr::null(),
        source_len: 0,
        x: config.x,
        y: config.y,
        width: config.max_width,
        height: config.max_height,
    };
    with_picture(image, Some(target), cache, format, |decoder| {
        let ok = match format {
            Format::Jpeg => jpeg::render(decoder, *config),
            Format::Png | Format::Gif => decode::render_bitmap(decoder, format, Some(config)),
        };
        *written = decoder.written;
        ok
    })
}

/// # Safety
/// The factory borrows a string of exactly len bytes for this call.
#[no_mangle]
unsafe extern "C" fn xp_book_image_decoder(path: *const u8, len: usize) -> u8 {
    // SAFETY: std::string::data is non-null even for the empty string.
    let path = unsafe { slice::from_raw_parts(path, len) };
    match decode::format(path) {
        Some(Format::Jpeg) => 1,
        Some(Format::Png) => 2,
        Some(Format::Gif) => 3,
        None => 0,
    }
}
