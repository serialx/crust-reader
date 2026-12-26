// SAFETY(unsafe_code): the reader oracle supplies initialized paths and exclusively borrowed target planes.
use super::*;

// Host oracle enters the same Physical::decode implementation as the reader.
#[no_mangle]
unsafe extern "C" fn xp_page_image_test_decode(
    target: *const Target,
    image: *const Image,
    cache: *const u8,
) -> u8 {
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

#[no_mangle]
unsafe extern "C" fn xp_page_image_test_format(path: *const u8, length: usize) -> u8 {
    decode::format(slice::from_raw_parts(path, length)).map_or(0, |format| format as u8 + 1)
}

#[no_mangle]
unsafe extern "C" fn xp_page_image_test_dimensions(
    path: *const u8,
    length: usize,
    width: &mut u16,
    height: &mut u16,
) -> u8 {
    dimensions(slice::from_raw_parts(path, length), width, height)
}
