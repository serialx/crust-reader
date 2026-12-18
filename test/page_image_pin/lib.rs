#![allow(dead_code)]

use core::{ffi::c_void, ptr, slice};
use std::cell::{Cell, RefCell};
static TEST_GUARD: std::sync::Mutex<()> = std::sync::Mutex::new(());
use xp_core::glyph::Surface;

#[path = "../../rust/crates/xp-ffi/src/book_policy.rs"]
mod book_policy;
#[path = "../../rust/crates/xp-ffi/src/gif.rs"]
mod gif;
#[path = "../../rust/crates/xp-ffi/src/image.rs"]
mod image;
#[path = "../../rust/crates/xp-ffi/src/png.rs"]
mod png;
mod book_parser {
    include!(concat!(env!("OUT_DIR"), "/book_parser.rs"));
}

mod direct {
    pub unsafe fn xp_native_render_target(out: *mut Target) -> u8 {
        out.write(super::VIEWER_TARGET.take().expect("unexpected target loan"));
        1
    }

    pub struct Target {
        pub glyphs: xp_core::glyph::GlyphTarget,
        pub native: *mut core::ffi::c_void,
        pub inverted: u8,
    }
}
mod images {
    include!(concat!(env!("OUT_DIR"), "/images.rs"));
}

thread_local! {
    static VIEWER_TARGET: Cell<Option<direct::Target>> = const { Cell::new(None) };
    static EXTRACT: Cell<bool> = const { Cell::new(false) };
    static FAULT: Cell<u32> = const { Cell::new(0) };
    static EVENTS: RefCell<Vec<u32>> = const { RefCell::new(Vec::new()) };
    static BYTES: RefCell<Vec<u8>> = const { RefCell::new(Vec::new()) };
    static CACHE_VALID: Cell<bool> = const { Cell::new(false) };
    static FAILED: Cell<bool> = const { Cell::new(false) };
    static FILES: RefCell<Vec<*mut c_void>> = const { RefCell::new(Vec::new()) };
    static DECODE_KIND: Cell<u8> = const { Cell::new(0) };
    static DROPS: Cell<usize> = const { Cell::new(0) };
    static OPERATIONS: Cell<usize> = const { Cell::new(0) };
    static REJECT_OPEN: Cell<bool> = const { Cell::new(false) };
}

unsafe fn mock_file(
    file: *mut c_void,
    operation: u32,
    _: *const u8,
    bytes: *mut u8,
    length: usize,
) -> usize {
    EVENTS.with(|events| events.borrow_mut().push(operation));
    if operation == 0 {
        FILES.with(|active| {
            let mut files = active.borrow_mut();
            assert!(!files.contains(&file));
            files.push(file);
        });
        file.cast::<usize>().add(1).write(0);
        file.cast::<usize>().add(2).write(0);
        // A native placement object can retain its own address.
        file.cast::<*mut c_void>().write(file);
        return 0;
    }
    FILES.with(|active| assert!(active.borrow().contains(&file)));
    let retained = file.cast::<*mut c_void>().read();
    assert_eq!(retained, file);
    assert_eq!(retained.cast::<*mut c_void>().read(), file);
    OPERATIONS.with(|count| count.set(count.get() + 1));
    match operation {
        1 => {
            FILES.with(|active| active.borrow_mut().retain(|p| *p != file));
            DROPS.with(|count| count.set(count.get() + 1));
            0
        }
        2 => usize::from(!REJECT_OPEN.with(Cell::get)),
        3 => {
            bytes.write_bytes(0, length);
            if CACHE_VALID.with(Cell::get) {
                bytes.write(4);
            }
            length
        }
        4 => {
            file.cast::<usize>().add(1).write(length);
            1
        }
        5 => {
            if DECODE_KIND.with(Cell::get) == 0 {
                8
            } else {
                decode_bytes().len()
            }
        }
        6 => {
            file.cast::<usize>().add(2).write(0);
            1
        }
        13 => file.cast::<usize>().add(1).read(),
        14 => {
            let offset = file.cast::<usize>().add(1).read();
            let input = decode_bytes();
            let count = length.min(input.len().saturating_sub(offset));
            ptr::copy_nonoverlapping(input.as_ptr().add(offset.min(input.len())), bytes, count);
            file.cast::<usize>().add(1).write(offset + count);
            count
        }
        15..=17 => {
            if FAULT.with(Cell::get) == operation {
                return 0;
            }
            file.cast::<usize>().add(1).write(0);
            file.cast::<usize>().add(2).write(1);
            1
        }
        18 => file.cast::<usize>().add(2).read(),
        19 => 300,
        21 => 80_000,
        8 | 9 => 80_000,
        10 => usize::from(FAULT.with(Cell::get) != 10),
        1000 => {
            let written = if FAULT.with(Cell::get) == 1000 {
                length - 1
            } else {
                length
            };
            BYTES.with(|out| {
                out.borrow_mut()
                    .extend_from_slice(slice::from_raw_parts(bytes, written))
            });
            written
        }
        _ => 0,
    }
}

fn decode_bytes() -> &'static [u8] {
    if DECODE_KIND.with(Cell::get) == 1 {
        include_bytes!("fixtures/tiny.png")
    } else {
        include_bytes!("fixtures/tiny.gif")
    }
}
unsafe fn mock_decode(_: *mut c_void, _: *const c_void, _: *const u8) -> u8 {
    2
}
unsafe fn mock_extract(_: *const c_void, _: u8) -> u8 {
    0
}
unsafe fn mock_log(_: *mut c_void, _: *const c_void, _: *const u8, _: u32, _: i32, _: i32) {}

mod assets {
    pub unsafe fn xp_assets_image_failed(path: *const u8, len: usize) -> bool {
        assert_eq!(core::slice::from_raw_parts(path, len), b"image.png");
        super::FAILED.with(core::cell::Cell::get)
    }
    use xp_core::assets::image::{Config, Services};
    pub unsafe fn render_image(_: &[u8], _: Config, services: &mut dyn Services) -> u32 {
        if super::EXTRACT.with(core::cell::Cell::get) {
            services.extract();
            return 0;
        }
        if !services.open_cache(b"cache\0") {
            return 0;
        }
        let mut bytes = [0; 8];
        assert_eq!(services.read(&mut bytes), 8);
        services.seek(0);
        let size = if super::DECODE_KIND.with(core::cell::Cell::get) == 0 {
            8
        } else {
            super::decode_bytes().len()
        };
        assert_eq!(services.size(), size);
        services.close();
        assert_eq!(services.heap(), (80_000, 80_000));
        assert_eq!(services.source_size(), Some(size));
        assert_eq!(
            services.decode(b"cache\0"),
            Some(super::FAULT.with(core::cell::Cell::get) != 2004)
        );
        1
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn target(pixels: &mut [u8; 8], plane: u8) -> direct::Target {
        direct::Target {
            glyphs: xp_core::glyph::GlyphTarget {
                buffer: pixels.as_mut_ptr(),
                buffer_len: 8,
                width: 8,
                height: 8,
                stride: 1,
                origin_y: 0,
                rows: 8,
                clip: xp_core::glyph::Clip {
                    left: 0,
                    top: 0,
                    right: 8,
                    bottom: 8,
                },
                orientation: 3,
                plane,
                absolute: 0,
                strip: 0,
                scanning: 0,
            },
            native: ptr::null_mut(),
            inverted: 0,
        }
    }

    fn draw(reject: bool) {
        REJECT_OPEN.with(|value| value.set(reject));
        DROPS.with(|value| value.set(0));
        OPERATIONS.with(|value| value.set(0));
        let mut pixels = [0xff; 8];
        let target = target(&mut pixels, 0);
        let path = match DECODE_KIND.with(Cell::get) {
            1 => c"image.png",
            2 => c"image.gif",
            _ => c"image.jpg",
        };
        unsafe {
            images::paint(
                &target,
                path.to_bytes(),
                b"source\0",
                0,
                0,
                4,
                4,
                false,
                false,
            )
        };
        assert!(FILES.with(|files| files.borrow().is_empty()));
        assert_eq!(
            DROPS.with(Cell::get),
            if EXTRACT.with(Cell::get) || reject {
                1
            } else {
                2
            }
        );
        assert!(
            OPERATIONS.with(Cell::get)
                >= if EXTRACT.with(Cell::get) {
                    1
                } else if reject {
                    2
                } else {
                    10
                }
        );
    }

    #[test]
    fn monochrome_images_leave_both_text_aa_planes_untouched() {
        for plane in [1, 2] {
            let mut pixels = [0x5a; 8];
            let target = target(&mut pixels, plane);
            OPERATIONS.with(|value| value.set(0));
            unsafe { images::paint(&target, b"image.jpg", b"source\0", 0, 0, 4, 4, false, true) };
            assert_eq!(pixels, [0x5a; 8]);
            assert_eq!(OPERATIONS.with(Cell::get), 0);
        }
    }

    #[test]
    fn direct_codecs_keep_both_file_cells_pinned() {
        let _guard = TEST_GUARD.lock().unwrap();
        for kind in [0, 1, 2] {
            BYTES.with(|bytes| bytes.borrow_mut().clear());
            DECODE_KIND.with(|value| value.set(kind));
            draw(false);
            BYTES.with(|bytes| {
                assert!(
                    bytes.borrow().len() >= 4,
                    "kind={kind}, events={:?}",
                    EVENTS.with(|e| e.borrow().clone())
                )
            });
            BYTES.with(|bytes| assert_eq!(&bytes.borrow()[..4], &[4, 0, 4, 0]));
        }
        DECODE_KIND.with(|value| value.set(0));
    }

    #[test]
    fn viewer_requires_the_packed_sink_to_accept_the_decoded_rows() {
        let _guard = TEST_GUARD.lock().unwrap();
        unsafe extern "C" fn write(raw: *mut c_void, op: u32, _: *const u8, _: usize) -> bool {
            let (accept, closed) = &mut *raw.cast::<(bool, bool)>();
            if op == 2 {
                *closed = true;
                return *accept;
            }
            true
        }
        let mut pixels = [0xff; 8];
        for (kind, path) in [(0, c"image.jpg"), (1, c"image.png")] {
            DECODE_KIND.set(kind);
            for accept in [false, true] {
                VIEWER_TARGET.set(Some(target(&mut pixels, 0)));
                let mut sink = (accept, false);
                let mut size = images::ViewerSize {
                    width: 4,
                    height: 4,
                    ..Default::default()
                };
                let output = images::ViewerOutput::Packed(ptr::from_mut(&mut sink).cast(), write);
                let result = unsafe { images::viewer(path.to_bytes(), &mut size, output) };
                assert!(sink.1);
                assert_eq!(result, if accept { Ok(()) } else { Err(false) });
                assert!(FILES.with(|files| files.borrow().is_empty()));
            }
        }
        DECODE_KIND.set(0);
    }

    #[test]
    fn jpeg_failure_closes_input_before_aborting_cache_and_freeing_decoder() {
        let _guard = TEST_GUARD.lock().unwrap();
        DECODE_KIND.with(|value| value.set(0));
        FAULT.with(|value| value.set(2004));
        EVENTS.with(|events| events.borrow_mut().clear());
        draw(false);
        EVENTS.with(|events| {
            let events = events.borrow();
            let close_input = events.iter().position(|op| *op == 2005).unwrap();
            let abort_cache = events.iter().position(|op| *op == 12).unwrap();
            let free_decoder = events.iter().position(|op| *op == 2006).unwrap();
            assert!(close_input < abort_cache && abort_cache < free_decoder);
        });
        FAULT.with(|value| value.set(0));
    }

    #[test]
    fn direct_dimensions_keep_files_pinned_and_failed_outputs_unchanged() {
        let _guard = TEST_GUARD.lock().unwrap();
        for (kind, path, size, open) in [
            (1, c"probe.PNG", 1, 15),
            (2, c"probe.GIF", 1, 16),
            (0, c"probe.JPEG", 256, 0),
        ] {
            DECODE_KIND.with(|value| value.set(kind));
            let (mut width, mut height) = (0x1234, 0x4321);
            assert_eq!(
                unsafe { images::dimensions(path.to_bytes(), &mut width, &mut height) },
                2
            );
            assert_eq!((width, height), (size, size));
            assert!(FILES.with(|files| files.borrow().is_empty()));
            if open != 0 {
                FAULT.with(|value| value.set(open));
                width = 0x1234;
                height = 0x4321;
                assert_eq!(
                    unsafe { images::dimensions(path.to_bytes(), &mut width, &mut height) },
                    1
                );
                assert_eq!((width, height), (0x1234, 0x4321));
                assert!(FILES.with(|files| files.borrow().is_empty()));
                FAULT.with(|value| value.set(0));
            }
        }
        DECODE_KIND.with(|value| value.set(0));
        let (mut width, mut height) = (0x1234, 0x4321);
        assert_eq!(
            unsafe {
                images::dimensions(
                    c"directory.png/image.svg".to_bytes(),
                    &mut width,
                    &mut height,
                )
            },
            0
        );
        assert_eq!((width, height), (0x1234, 0x4321));
    }

    #[test]
    fn placement_address_survives_all_operations_and_drop() {
        let _guard = TEST_GUARD.lock().unwrap();
        draw(false);
    }
    #[test]
    fn early_open_failure_destroys_the_same_placement_object_once() {
        let _guard = TEST_GUARD.lock().unwrap();
        draw(true);
    }
    #[test]
    fn extraction_keeps_the_file_pinned_and_removes_only_a_failed_stream() {
        let _guard = TEST_GUARD.lock().unwrap();
        unsafe fn stream(
            owner: *mut c_void,
            source: &[u8],
            sink: xp_core::book::io::Sink,
            file: *mut c_void,
            recovery: bool,
        ) -> Result<bool, ()> {
            assert!(!recovery);
            assert!(owner.is_null());
            assert_eq!(source, b"source");
            let payload = b"extracted image bytes";
            Ok(sink(file, payload.as_ptr(), payload.len()) != 0)
        }
        for fault in [0, 10, 1000] {
            FAULT.with(|value| value.set(fault));
            EVENTS.with(|events| events.borrow_mut().clear());
            BYTES.with(|bytes| bytes.borrow_mut().clear());
            EXTRACT.with(|value| value.set(true));
            unsafe {
                images::set_extractor(ptr::null_mut(), Some(stream));
            }
            draw(false);
            unsafe {
                images::set_extractor(ptr::null_mut(), None);
            }
            let expected: &[u32] = match fault {
                0 => &[0, 7, 10, 1000, 11, 6, 1],
                10 => &[0, 7, 10, 1],
                _ => &[0, 7, 10, 1000, 11, 6, 12, 1],
            };
            EVENTS.with(|events| assert_eq!(events.borrow().as_slice(), expected));
            if fault == 0 {
                BYTES.with(|bytes| assert_eq!(&*bytes.borrow(), b"extracted image bytes"));
            }
        }
        EVENTS.with(|events| events.borrow_mut().clear());
        draw(false);
        EVENTS.with(|events| assert_eq!(events.borrow().as_slice(), &[0, 1]));
        EXTRACT.with(|value| value.set(false));
        FAULT.with(|value| value.set(0));
    }

    #[test]
    fn probe_uses_the_existing_cache_header_rules_and_failed_path_range() {
        let _guard = TEST_GUARD.lock().unwrap();
        REJECT_OPEN.with(|value| value.set(false));
        for valid in [false, true] {
            CACHE_VALID.with(|value| value.set(valid));
            assert_eq!(unsafe { images::needs_decode(b"image.png", 4, 4) }, !valid);
        }
        FAILED.with(|value| value.set(true));
        EVENTS.with(|events| events.borrow_mut().clear());
        assert!(!unsafe { images::needs_decode(b"image.png", 4, 4) });
        EVENTS.with(|events| assert!(events.borrow().is_empty()));
        FAILED.with(|value| value.set(false));
        CACHE_VALID.with(|value| value.set(false));
    }
}
