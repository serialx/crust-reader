// SAFETY(unsafe_code): the reader oracle supplies initialized paths and exclusively borrowed target planes.
use super::*;

#[repr(C)]
struct Probe {
    format: u32,
    width: u16,
    height: u16,
}

// Host oracle enters the same Physical::decode implementation as the reader.
#[no_mangle]
unsafe extern "C" fn xp_page_image_test_decode(
    target: *const Target,
    image: &Image,
    cache: *const u8,
    probe: Option<&mut Probe>,
) -> u8 {
    if let Some(out) = probe {
        // SAFETY: Oracle.cpp lends a terminated path with path_len bytes before the NUL.
        let path = slice::from_raw_parts(image.path, image.path_len);
        out.format = decode::format(path).map_or(0, |kind| kind as u32 + 1);
        return dimensions(path, &mut out.width, &mut out.height);
    }
    // SAFETY: the render case supplies a live target and cache string.

    let mut file = core::pin::pin!(File {
        storage: FileStorage {
            words: [MaybeUninit::uninit(); if size_of::<usize>() == 4 { 3 } else { 8 }]
        },
        pinned: PhantomPinned,
    });
    let mut physical = Physical {
        target: Some(&*target),
        image: ptr::read(image),
        file: file.as_mut(),
        cache,
        initialized: false,
        shortage: false,
        retry_shortage: false,
        dither_images: false,
        write_cache: true,
    };
    physical.scalar(FileOp::Init, 0);
    physical.initialized = true;
    match physical.decode(core::ffi::CStr::from_ptr(cache.cast()).to_bytes_with_nul()) {
        None => 0,
        Some(false) => 1,
        Some(true) => 2,
    }
}
