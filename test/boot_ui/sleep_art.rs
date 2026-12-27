//! Host preparation. Compile the same packed row writers and PNG pipeline as the panel.
#[path = "../../rust/crates/xp-ffi/src/app/sleep_art/mod.rs"]
mod art;
#[path = "../../rust/crates/xp-ffi/src/image.rs"]
mod image;
#[path = "../../rust/crates/xp-ffi/src/png.rs"]
mod png;

use art::*;
use std::{
    cell::RefCell,
    fmt::Write,
    fs,
    path::PathBuf,
    process::{Command, Stdio},
};
use xp_core::image::frame::Target;

#[derive(Default)]
struct Heap {
    sizes: Vec<usize>,
    fail: usize,
}
impl Scratch for Heap {
    fn admit(&mut self, len: usize) -> Paint {
        self.sizes.push(len);
        if self.fail == self.sizes.len() {
            return Err(Refused);
        }
        Ok(())
    }
}

#[derive(Clone)]
struct Rows<'a> {
    h: Header,
    at: i32,
    fail: i32,
    trace: &'a RefCell<String>,
}
impl Bitmap for Rows<'_> {
    fn header(&self) -> Header {
        self.h
    }
    fn seek_undithered(&mut self, row: i32) -> Paint {
        write!(self.trace.borrow_mut(), "s{row}").unwrap();
        self.at = row;
        Ok(())
    }
    fn next(&mut self, packed: &mut [u8], file: &mut [u8]) -> Paint {
        write!(self.trace.borrow_mut(), "r{}", self.at).unwrap();
        if self.at == self.fail {
            return Err(Refused);
        }
        assert_eq!(packed.len(), (self.h.width as usize).div_ceil(4));
        assert_eq!(file.len(), self.h.row_bytes);
        for (i, b) in packed.iter_mut().enumerate() {
            *b = (73 * self.at + 29 * i as i32 + 3) as u8;
        }
        self.at += 1;
        Ok(())
    }
}

struct File<'a> {
    bytes: Vec<u8>,
    at: usize,
    trace: &'a RefCell<String>,
}
impl Input for File<'_> {
    fn seek(&mut self, at: u32) -> bool {
        write!(self.trace.borrow_mut(), "s{at}").unwrap();
        self.at = at as usize;
        true
    }
    fn skip(&mut self, n: u32) {
        self.at += n as usize;
    }
    fn byte(&mut self) -> Option<u8> {
        let value = self.bytes.get(self.at).copied()?;
        self.at += 1;
        Some(value)
    }
    fn read(&mut self, row: &mut [u8]) -> usize {
        write!(self.trace.borrow_mut(), "r{}", self.at).unwrap();
        let Some(data) = self.bytes.get(self.at..self.at + row.len()) else {
            return 0;
        };
        row.copy_from_slice(data);
        self.at += row.len();
        row.len()
    }
}

fn bgra(w: i32, h: i32, alpha: u8) -> Vec<u8> {
    let mut bytes = vec![0; 54];
    bytes[..2].copy_from_slice(b"BM");
    bytes[10] = 54;
    bytes[14] = 40;
    bytes[18..22].copy_from_slice(&w.to_le_bytes());
    bytes[22..26].copy_from_slice(&h.to_le_bytes());
    bytes[26] = 1;
    bytes[28] = 32;
    for i in 0..w * h.abs() {
        let a = if alpha == 1 {
            [0, 7, 8, 128, 255, 241, 80, 81][i as usize % 8]
        } else {
            alpha
        };
        bytes.extend_from_slice(&[(i * 53) as u8, (i * 13) as u8, (i * 83) as u8, a]);
    }
    bytes
}

fn native(input: &str) -> String {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../..");
    let source = |name: &str| {
        fs::read_to_string(root.join("test/viewer_page/reference").join(name)).unwrap()
    };
    let sleep = fs::read_to_string(root.join("test/boot_ui/parent/SleepActivity.inc")).unwrap();
    let viewer = source("ViewerImagePresentation.cpp");
    let header = source("ViewerImagePresentation.h");
    let mut methods = String::new();
    for (text, start, end) in [
        (&sleep, "struct OverlayBmpInfo", "bool isValidPngHeader"),
        (
            &sleep,
            "bool parseOverlayBmpHeader",
            "bool renderTransparentOverlayPass",
        ),
        (
            &sleep,
            "enum class AlphaScanResult",
            "#if FREEINK_DRIVER_UC8253_X3",
        ),
        (
            &header,
            "struct PlacedSleepBitmap",
            "// Packed source pixels",
        ),
        (
            &viewer,
            "PlacedSleepBitmap::PlacedSleepBitmap",
            "bool ViewerImagePresentation::readPlacedBitmap",
        ),
    ] {
        let body = &text[text.find(start).unwrap()..];
        methods.push_str(&body[..body.find(end).unwrap()]);
    }
    let dir = std::env::temp_dir().join(format!("sleep-pixels-{}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    fs::write(dir.join("painters.inc"), methods).unwrap();
    let mut functions = String::new();
    for name in [
        "HalDisplay::GrayscaleMode sleepGrayscaleMode(",
        "bool useOriginalCoverThresholds(",
        "SleepActivity::BmpProbe SleepActivity::renderScreenReadyBmp(",
        "SleepActivity::BmpProbe SleepActivity::renderBmpFile(",
        "bool SleepActivity::renderCustomSleepBmp(",
        "bool SleepActivity::renderSleepOverlayPath(",
        "void SleepActivity::renderTransparentCustomSleepScreen(",
        "bool SleepActivity::renderBookCoverFile(",
    ] {
        let body = &sleep[sleep.find(name).unwrap()..];
        functions.push_str(&body[..body.find("\n}").unwrap() + 2]);
        functions.push('\n');
    }
    let start = sleep
        .find("constexpr char TRANSPARENT_SLEEP_ROOT_BMP")
        .unwrap();
    functions.insert_str(
        0,
        &sleep[start
            ..sleep
                .find("constexpr size_t MAX_SLEEP_FILE_NAME_LEN")
                .unwrap()],
    );
    fs::write(dir.join("transactions.inc"), functions).unwrap();
    assert!(Command::new("python3").arg("-B").arg("-c")
        .arg("from fixtures import bitmap; from pathlib import Path; import sys; bitmap(Path(sys.argv[1]), overlay=True)")
        .arg(dir.join("overlay.bmp")).current_dir(root.join("test/ui_screens")).status().unwrap().success());
    fs::write(dir.join("cases"), input).unwrap();
    let planes = fs::read_to_string(root.join("test/boot_ui/parent/Planes.inc")).unwrap();
    fs::write(dir.join("planes.inc"), planes).unwrap();
    let exe = dir.join("native");
    assert!(Command::new("c++")
        .arg("-std=c++20")
        .arg("-I")
        .arg(&dir)
        .arg("-I")
        .arg(root.join("lib/Memory"))
        .arg("-I")
        .arg(root.join("src/activities/boot_sleep"))
        .arg(root.join("test/boot_ui/SleepArt.cpp"))
        .arg("-o")
        .arg(&exe)
        .status()
        .unwrap()
        .success());
    let result = Command::new(exe)
        .current_dir(&dir)
        .stdin(Stdio::from(fs::File::open(dir.join("cases")).unwrap()))
        .output()
        .unwrap();
    assert!(result.status.success());
    let result = String::from_utf8(result.stdout).unwrap();
    let mut lines = result.split_inclusive('\n');
    let hash = lines.next().unwrap().trim().parse().unwrap();
    transactions::compare(&mut lines, fs::read(dir.join("overlay.bmp")).unwrap(), hash);
    fs::remove_dir_all(dir).unwrap();
    lines.collect()
}

fn header(width: i32, height: i32, bpp: u16, top_down: bool) -> Header {
    Header {
        width,
        height,
        bpp,
        top_down,
        row_bytes: (width as usize * bpp as usize).div_ceil(32) * 4,
        gray: bpp != 1,
    }
}

fn screen(width: i32, height: i32, crop: bool) -> Screen {
    Screen {
        width,
        height,
        crop,
        filter: Filter::None,
    }
}

#[test]
fn native_order_and_pixels() {
    let mut input = String::new();
    let mut expected = band_traces();
    let bands = expected.len();
    for (w, h) in [
        (1, 1),
        (6, 9),
        (27, 7),
        (9, 33),
        (57, 63),
        (2048, 3),
        (3, 3072),
    ] {
        for top in [false, true] {
            for crop in [false, true] {
                let screen = screen(13, 17, crop);
                let p = xp_ui::boot::placement(w, h, 13, 17, crop);
                for bits in [1, 2, 4, 8, 24, 32] {
                    for variant in 0..6 {
                        let trace = RefCell::new(String::new());
                        let window = match variant {
                            1 => Some(0..4),
                            2 => Some(4..11),
                            3 => Some(11..17),
                            _ => None,
                        };
                        let fail = if variant == 5 { 1 } else { -1 };
                        let white = variant != 4;
                        let (first, end) = window.as_ref().map_or((-1, -1), |r| (r.start, r.end));
                        write!(
                            input,
                            "{w} {h} {bits} {} {fail} 13 17 {} {} {} {} {first} {end} {}",
                            top as u8,
                            p.x,
                            p.y,
                            p.crop_x.to_bits(),
                            p.crop_y.to_bits(),
                            white as u8
                        )
                        .unwrap();
                        let pixel = |x: i32, y: i32, l: u8| {
                            write!(trace.borrow_mut(), "p{x},{y},{l}").unwrap()
                        };
                        let mut heap = Heap::default();
                        let status = if bits == 32 {
                            let mut bytes =
                                bgra(w, if top { -h } else { h }, [0, 255, 1, 8, 1, 1][variant]);
                            if variant == 3 {
                                bytes[30] = 3;
                            }
                            if variant == 4 {
                                bytes[28] = 24;
                            }
                            if variant == 5 {
                                bytes.truncate(54 + 4 * w as usize - 1);
                            }
                            write!(input, " {}", bytes.len()).unwrap();
                            for b in &bytes {
                                write!(input, " {b}").unwrap();
                            }
                            let mut file = File {
                                bytes,
                                at: 0,
                                trace: &trace,
                            };
                            match alpha(&mut file, &mut heap) {
                                Ok(None) => "regular",
                                Err(_) => "err",
                                Ok(Some(mut a)) => {
                                    if a.read(screen, &mut 0, |x, y, l| {
                                        pixel(x, y, l);
                                        Ok(())
                                    })
                                    .is_ok()
                                    {
                                        "ok"
                                    } else {
                                        "err"
                                    }
                                }
                            }
                        } else {
                            let h = header(w, h, bits, top);
                            let mut rows = Rows {
                                h,
                                at: 0,
                                fail,
                                trace: &trace,
                            };
                            let place = bmp::Placed::new(screen, h).unwrap();
                            if place
                                .read(&mut rows, window, &mut 0, white, &mut heap, |x, y, l, _| {
                                    pixel(x, y, l);
                                    Ok(())
                                })
                                .is_ok()
                            {
                                "ok"
                            } else {
                                "err"
                            }
                        };
                        input.push('\n');
                        expected.push(trace.into_inner() + status);
                    }
                }
            }
        }
    }
    let result = native(&input);
    assert_eq!(result.lines().count(), expected.len());
    for (i, (rust, cpp)) in expected.iter().zip(result.lines()).enumerate() {
        assert_eq!(rust, cpp, "native case {i}");
    }
    println!(
        "{bands} paired plane transfers and {} paired BMP seek/read/pixel traces",
        expected.len() - bands
    );
}

#[derive(Default)]
struct Display {
    events: String,
    installed: Option<(bool, bool)>,
    fail: &'static str,
}

impl Display {
    fn record(&mut self, name: &str) -> Paint {
        write!(&mut self.events, "{name} ").unwrap();
        if self.fail == name {
            Err(Refused)
        } else {
            Ok(())
        }
    }
}

impl Transfer for Display {
    fn half(&mut self) {
        self.events.push_str("half ");
    }
    fn base(&mut self, base: Base) -> bool {
        self.record(match base {
            Base::Half => "base",
            Base::Direct => "direct",
            Base::Absolute => "absolute",
        })
        .is_ok()
    }
    fn copy(&mut self, p: Plane) {
        self.events.push_str(match p {
            Plane::Lsb => "lsb ",
            Plane::Msb => "msb ",
            Plane::Bw => unreachable!(),
        });
    }
    fn display_gray(&mut self) {
        self.events.push_str("gray ");
    }
}
impl Bands for Display {
    fn blank(&mut self) {
        self.events.push_str("blank ");
    }
    fn has_background(&self) -> bool {
        self.fail != "missing"
    }
    fn prepare_background(&mut self) -> Paint {
        self.record("prepare")
    }
    fn reset_background(&mut self) {
        self.events.push_str("reset ");
    }
    fn copy_background(&mut self, _: &mut Frame, _: bool) -> Paint {
        self.record("copy")
    }
    fn pass(&mut self, p: Plane) {
        self.events.push_str(match p {
            Plane::Lsb => "pass1 ",
            Plane::Msb => "pass2 ",
            Plane::Bw => unreachable!(),
        });
    }
    fn install(&mut self, _: &Frame, absolute: bool, invert: bool) -> Paint {
        self.installed = Some((absolute, invert));
        self.record("install")
    }
    fn uninstall(&mut self) {
        self.events.push_str("drop ");
    }
}

fn band_traces() -> Vec<String> {
    let mut result = Vec::new();
    let screen = screen(8, 8, false);
    let h = header(8, 8, 2, true);
    let trace = RefCell::default();
    let frame = Frame::plain(screen, h, &mut Heap::default(), || {
        Ok(Rows {
            h,
            at: 0,
            fail: -1,
            trace: &trace,
        })
    })
    .unwrap();
    let art = Frame::overlay(screen).unwrap();
    let page = Frame::page(screen, &mut Heap::default()).unwrap();
    for board in 0..3 {
        for gray in [false, true] {
            let panel = Panel {
                ssd: board == 0,
                ultra_x4: board == 2,
                inverted: false,
                absolute: board == 0,
                direct: board == 1,
            };
            // The same transfers as a sparse overlay. The page is already in the frame.
            let events = |frame: &Frame| {
                let mut out = Display::default();
                frame
                    .show(&panel, gray, false, &mut Heap::default(), &mut out)
                    .unwrap();
                (out.events, out.installed)
            };
            let (sparse, installed) = events(&art);
            assert_eq!(
                events(&page),
                (
                    sparse.strip_prefix("prepare ").unwrap().to_owned(),
                    installed
                )
            );
        }
    }
    for source in [&frame, &art] {
        for gray in [false, true] {
            for board in 0..3 {
                for supported in [false, true] {
                    for inverted in [false, true] {
                        let panel = Panel {
                            ssd: board == 0,
                            ultra_x4: board == 2,
                            inverted,
                            absolute: board == 0 && supported,
                            direct: board != 0 && supported,
                        };
                        let base = if panel.ssd { "absolute" } else { "direct" };
                        for fail in ["", "prepare", "install", base] {
                            let mut out = Display {
                                fail,
                                ..Display::default()
                            };
                            let ok = source
                                .show(&panel, gray, false, &mut Heap::default(), &mut out)
                                .is_ok();
                            result.push(out.events + if ok { "ok" } else { "err" });
                        }
                    }
                }
            }
        }
    }
    result
}

fn target(buf: &mut [u8], width: i32, height: i32, mode: u8) -> Target {
    Target {
        data: buf.as_mut_ptr(),
        len: buf.len(),
        stride: (width + 7) / 8,
        origin: 0,
        rows: height,
        width,
        height,
        mode,
        orientation: 3,
        absolute: u8::from(mode != 0),
    }
}

#[test]
fn white_samples_masks_and_refusals() {
    let screen = screen(8, 2, false);
    let mut heap = Heap::default();
    let mut frame = Frame::overlay(screen).unwrap();
    let mut pixels = [0; 2];
    let trace = RefCell::default();
    let h = header(8, 2, 2, true);
    let mut source = Rows {
        h,
        at: 0,
        fail: -1,
        trace: &trace,
    };
    frame.regular(screen, h, &mut source, &mut heap).unwrap();
    // First four levels 0,0,0,3. White stays transparent in the regular BMP.
    let bg = [0x00, 0xff];
    unsafe { frame.paint(target(&mut pixels, 8, 2, 0), Some(&bg), false, false) }.unwrap();
    assert_eq!(pixels[0], 0);
    frame.pixel(3, 0, 3, &mut heap).unwrap();
    unsafe { frame.paint(target(&mut pixels, 8, 2, 0), Some(&bg), false, false) }.unwrap();
    assert_eq!(pixels[0], 0x10);
    unsafe { frame.paint(target(&mut pixels, 8, 2, 0), Some(&bg), true, false) }.unwrap();
    assert_eq!(pixels[0] & 0xf0, 0x10);
    assert_eq!(heap.sizes, [6, 48]);
    let mut failed = Frame::overlay(screen).unwrap();
    assert!(failed
        .pixel(
            0,
            0,
            0,
            &mut Heap {
                fail: 1,
                ..Heap::default()
            },
        )
        .is_err());
    assert!(unsafe { failed.paint(target(&mut pixels, 8, 2, 0), None, false, false) }.is_err());
    let mut file = File {
        bytes: bgra(8, 2, 8),
        at: 0,
        trace: &trace,
    };
    assert!(alpha(
        &mut file,
        &mut Heap {
            fail: 1,
            ..Heap::default()
        }
    )
    .is_err());
    let mut file = File {
        bytes: bgra(8, 2, 8),
        at: 0,
        trace: &trace,
    };
    file.bytes.pop();
    let mut valid = alpha(&mut file, &mut heap).unwrap().unwrap();
    assert!(valid.read(screen, &mut 0, |_, _, _| Ok(())).is_err());
    let invalid = Header {
        row_bytes: 8193,
        ..h
    };
    assert!(Frame::plain(screen, invalid, &mut heap, || Ok(source.clone())).is_err());
    let changed = Header { bpp: 1, ..h };
    assert!(Frame::plain(screen, changed, &mut heap, || Ok(source)).is_err());
}

#[test]
fn single_cover_checked_windows() {
    for top_down in [false, true] {
        for (width, height) in [(528, 792), (528, 640), (240, 300), (790, 600)] {
            for filter in [Filter::None, Filter::Mono, Filter::Inverted] {
                let screen = Screen {
                    filter,
                    ..screen(528, 792, false)
                };
                let h = header(width, height, 2, top_down);
                let trace = RefCell::new(String::new());
                let png = Png::new(screen, 40, 50).unwrap();
                let prepare = |heap: &mut Heap, fail: i32| {
                    trace.borrow_mut().clear();
                    let reopen = || {
                        Ok(Rows {
                            h,
                            at: 0,
                            trace: &trace,
                            fail,
                        })
                    };
                    Frame::cover(
                        screen,
                        h,
                        true,
                        heap,
                        reopen,
                        Some(&png),
                        |frame: &mut Frame, heap: &mut Heap| {
                            assert!(heap.sizes.len() <= 4);
                            trace.borrow_mut().push('P');
                            frame.pixel(0, 380, 3, heap).unwrap();
                            Ok(())
                        },
                    )
                };
                let mut heap = Heap::default();
                let frame = prepare(&mut heap, -1).unwrap();
                let log = trace.borrow();
                if width == 528 && height == 792 {
                    assert!(log.starts_with("s371r371"));
                    assert!(log.contains(if top_down { "Ps0r0" } else { "Ps421r421" }));
                    assert_eq!(log.matches('r').count(), 792);
                    assert_eq!(heap.sizes.iter().filter(|&&n| n == 8184).count(), 12);
                }
                drop(log);
                let mut buf = vec![0; 66 * 792];
                unsafe { frame.paint(target(&mut buf, 528, 792, 0), None, false, false) }.unwrap();
                assert_ne!(buf[380 * 66] & 0x80, 0);
                if width == 528 && height == 792 {
                    let sample = if top_down { 3 } else { (791 * 73 + 3) as u8 };
                    let white = sample >> 6 == 3;
                    assert_eq!(buf[0] & 0x80 != 0, white ^ (filter == Filter::Inverted));
                }
                drop(frame);
                for fail in 1..=heap.sizes.len() {
                    let mut denied = Heap {
                        fail,
                        ..Heap::default()
                    };
                    assert!(prepare(&mut denied, -1).is_err());
                    assert_eq!(denied.sizes.len(), fail);
                }
                assert!(prepare(&mut Heap::default(), 0).is_err());
            }
        }
    }
}

struct PngIo {
    bytes: &'static [u8],
    target: Option<Target>,
    events: Vec<(u32, usize)>,
}

impl PngIo {
    fn services(&mut self) -> png::Callbacks {
        use std::ffi::c_void;
        unsafe extern "C" fn read(
            raw: *mut c_void,
            offset: u32,
            dest: *mut u8,
            len: usize,
        ) -> usize {
            let io = unsafe { &mut *raw.cast::<PngIo>() };
            io.events.push((offset, len));
            let Some(data) = io.bytes.get(offset as usize..) else {
                return 0;
            };
            let count = len.min(data.len());
            unsafe { std::ptr::copy_nonoverlapping(data.as_ptr(), dest, count) };
            count
        }
        unsafe extern "C" fn lend(raw: *mut c_void, out: *mut Target) {
            unsafe { out.write((*raw.cast::<PngIo>()).target.unwrap()) };
        }
        unsafe extern "C" fn write(_: *mut c_void, _: u32, _: *const u8, _: usize) -> bool {
            false
        }
        unsafe extern "C" fn progress(raw: *mut c_void) {
            unsafe { (*raw.cast::<PngIo>()).events.push((u32::MAX, 0)) };
        }
        png::Callbacks {
            context: std::ptr::from_mut(self).cast(),
            read,
            target: self.target.map(|_| lend as _),
            write,
            progress,
            size: self.bytes.len() as u32,
            diagnostic: None,
        }
    }
}

#[test]
fn png_planes_match_direct_decoder_and_progress() {
    const LARGE: &[u8] = include_bytes!("../plugin_picker_layout/fixtures/picker.png");
    const TINY: &[u8] = include_bytes!("../page_image_pin/fixtures/tiny.png");
    let mut io = PngIo {
        bytes: &LARGE[..10],
        target: None,
        events: Vec::new(),
    };
    assert!(unsafe { Png::probe(screen(64, 80, false), &io.services()) }.is_err());
    for bytes in [TINY, LARGE] {
        for crop in [false, true] {
            let screen = screen(64, 80, crop);
            io.bytes = bytes;
            io.target = None;
            let png = unsafe { Png::probe(screen, &io.services()) }.unwrap();
            io.events.clear();
            let mut frame = Frame::overlay(screen).unwrap();
            unsafe {
                png.decode(
                    &io.services(),
                    Destination::Dense(&mut frame),
                    &mut Heap::default(),
                )
            }
            .unwrap();
            let reads = std::mem::take(&mut io.events);
            if bytes.len() == LARGE.len() {
                assert!(reads.contains(&(u32::MAX, 0)));
            }
            for mode in 0..=2 {
                let bg = [0x5a; 640];
                let mut dest = [0; 640];
                let mut direct = bg;
                io.target = Some(target(&mut direct, 64, 80, mode));
                unsafe { png.buffered(&io.services()) }.unwrap();
                assert_eq!(reads, std::mem::take(&mut io.events));
                unsafe { frame.paint(target(&mut dest, 64, 80, mode), Some(&bg), false, true) }
                    .unwrap();
                assert_eq!(dest, direct);
            }
            io.target = None;
            let mut frame = Frame::overlay(screen).unwrap();
            assert!(unsafe {
                png.decode(
                    &io.services(),
                    Destination::Dense(&mut frame),
                    &mut Heap {
                        fail: 1,
                        ..Heap::default()
                    },
                )
            }
            .is_err());
            io.bytes = &bytes[..bytes.len() / 2];
            let mut frame = Frame::overlay(screen).unwrap();
            assert!(unsafe {
                png.decode(
                    &io.services(),
                    Destination::Dense(&mut frame),
                    &mut Heap::default(),
                )
            }
            .is_err());
        }
    }
}

/// Physical rows of a page, and a sparse overlay and a whole panel over them.
#[test]
fn whole_panel_equals_sparse_blocks() {
    for (w, h) in [(528, 792), (480, 800), (792, 528), (800, 480)] {
        let screen = screen(w, h, false);
        for orientation in 0..4u8 {
            let (pw, ph) = if orientation & 1 == 0 { (h, w) } else { (w, h) };
            let stride = pw as usize / 8;
            let page: Vec<u8> = (0..stride * ph as usize)
                .map(|i| (i * i / 7 + i * 13) as u8)
                .collect();
            let draw = |frame: &mut Frame, heap: &mut Heap| {
                for y in h / 4..h * 3 / 4 {
                    for x in (y % 5..w).step_by(3) {
                        frame.pixel(x, y, ((x + y) / 3 % 4) as u8, heap).unwrap();
                    }
                }
            };
            let mut heap = Heap::default();
            let mut sparse = Frame::overlay(screen).unwrap();
            draw(&mut sparse, &mut heap);
            // The blocks never cost more than the largest panel.
            let mut tall = Frame::overlay(screen).unwrap();
            let mut heap = Heap::default();
            assert!((0..h).any(|y| tall.pixel(0, y, 0, &mut heap).is_err()));
            let block = heap.sizes[0];
            let blocks: usize = heap.sizes.iter().sum();
            let panel = (w * h / 4) as usize;
            assert!(blocks <= panel && blocks + block > panel);
            for invert in [false, true] {
                let mut heap = Heap::default();
                let mut whole = Frame::page(screen, &mut heap).unwrap();
                // In pieces of at most 8 KiB.
                assert_eq!(heap.sizes.iter().sum::<usize>(), (w * h / 4) as usize);
                assert!(heap.sizes.iter().all(|&n| n <= 8192));
                for (i, rows) in page.chunks(stride * 80).enumerate() {
                    whole.background(orientation, i as i32 * 80, stride, rows, invert);
                }
                draw(&mut whole, &mut heap);
                for (mode, absolute) in [
                    (0, false),
                    (0, true),
                    (1, true),
                    (2, true),
                    (1, false),
                    (2, false),
                ] {
                    let paint = |frame: &Frame, background, invert| {
                        let mut bytes = vec![0x33; page.len()];
                        let target = Target {
                            orientation,
                            ..target(&mut bytes, pw, ph, mode)
                        };
                        unsafe { frame.paint(target, background, invert, absolute) }.unwrap();
                        bytes
                    };
                    assert!(
                        paint(&sparse, Some(&page[..]), invert) == paint(&whole, None, false),
                        "{w}x{h} orientation {orientation} mode {mode} absolute {absolute}"
                    );
                }
            }
        }
    }
}

/// An overlay that fills its blocks keeps them, takes the page once below them
/// and once in the other rows, and goes on. No file row is read a second time,
/// but for the one that did not fit.
#[test]
fn settled_overlay_equals_the_whole_panel() {
    for (w, h) in [(528, 792), (480, 800), (792, 528), (800, 480)] {
        let screen = screen(w, h, false);
        for (case, orientation) in (0..16).map(|n| (n, (n % 4) as u8)) {
            let (alpha_art, down, invert) = (case & 4 != 0, case & 8 != 0, case & 2 != 0);
            let (pw, ph) = if orientation & 1 == 0 { (h, w) } else { (w, h) };
            let stride = pw as usize / 8;
            let page: Vec<u8> = (0..stride * ph as usize)
                .map(|i| (i * i / 7 + i * 13) as u8)
                .collect();
            let trace = RefCell::default();
            let head = header(w, h, 2, down);
            let mut bytes = bgra(w, if down { -h } else { h }, 1);
            // Rows without a picture on both sides of the first drawn ones.
            for (i, p) in bytes[54..].chunks_exact_mut(4).enumerate() {
                let (x, y) = (i as i32 % w, i as i32 / w);
                p.copy_from_slice(&[(x * 3 + y) as u8, (y * 5) as u8, (x + y) as u8, 0]);
                p[3] = if y < 40 || (y / 16) % 9 == 4 {
                    0
                } else {
                    (x * 7 + y * 3) as u8
                };
            }
            let mut file = File {
                bytes,
                at: 0,
                trace: &trace,
            };
            let mut art = alpha(&mut file, &mut Heap::default()).unwrap().unwrap();
            let mut draw = |frame: &mut Frame, heap: &mut Heap| {
                if alpha_art {
                    frame.alpha(screen, &mut art, heap)
                } else {
                    let mut rows = Rows {
                        h: head,
                        at: 0,
                        fail: -1,
                        trace: &trace,
                    };
                    frame.regular(screen, head, &mut rows, heap)
                }
            };
            let copy = |frame: &mut Frame| {
                for (i, rows) in page.chunks(stride * 80).enumerate() {
                    frame.background(orientation, i as i32 * 80, stride, rows, invert);
                }
            };
            let mut whole = Frame::page(screen, &mut Heap::default()).unwrap();
            copy(&mut whole);
            draw(&mut whole, &mut Heap::default()).unwrap();
            assert!(!whole.page_again());

            trace.borrow_mut().clear();
            let mut heap = Heap::default();
            let mut frame = Frame::overlay(screen).unwrap();
            assert!(!frame.settle(&mut heap));
            assert!(draw(&mut frame, &mut heap).is_err());
            assert!(frame.settle(&mut heap));
            assert!(!frame.settle(&mut heap));
            copy(&mut frame);
            assert!(frame.page_again());
            copy(&mut frame);
            assert!(!frame.page_again());
            draw(&mut frame, &mut heap).unwrap();
            let reads = trace.borrow().matches('r').count();
            assert_eq!(reads, h as usize + 1);
            // The levels of the panel, a place for each eight rows, and row buffers.
            let rows = if alpha_art {
                4 * w as usize
            } else {
                2 * ((w as usize).div_ceil(4) + head.row_bytes)
            };
            assert_eq!(
                heap.sizes.iter().sum::<usize>(),
                (w * h / 4 + h / 8) as usize + rows
            );
            for (mode, absolute) in [(0, true), (1, true), (2, true), (1, false), (2, false)] {
                let paint = |frame: &Frame| {
                    let mut bytes = vec![0x33; page.len()];
                    let target = Target {
                        orientation,
                        ..target(&mut bytes, pw, ph, mode)
                    };
                    unsafe { frame.paint(target, None, false, absolute) }.unwrap();
                    bytes
                };
                assert!(
                    paint(&frame) == paint(&whole),
                    "{w}x{h} case {case} mode {mode} absolute {absolute}"
                );
            }
        }
    }
}

#[test]
fn tall_overlays_use_the_whole_panel() {
    for (w, h, limit) in [(528, 792, 528), (480, 800, 533)] {
        let screen = screen(w, h, false);
        let dense = |w, h| Png::new(screen, w, h).unwrap().dense(screen);
        assert!(!dense(96, 128));
        assert!(!dense(300, limit - 32));
        assert!(dense(300, limit + 32));
        assert!(dense(w, h));
        assert!(dense(2 * w, 2 * h));
        assert!(!dense(2 * w, h / 2));
    }
}

/// Refuse each allocation once. The overlay is shown in the smaller frame, or
/// the reason is memory. A damaged file and a lost page have their own reasons.
#[test]
fn refused_overlays_name_the_reason() {
    #[derive(Default)]
    struct Why {
        heap: Heap,
        limit: usize,
        why: Reason,
    }
    impl Scratch for Why {
        fn admit(&mut self, len: usize) -> Paint {
            if self.limit != 0 && self.heap.sizes.iter().sum::<usize>() + len > self.limit {
                return Err(Refused);
            }
            self.heap.admit(len)
        }
        fn because(&mut self, why: Reason) {
            self.why = why;
        }
    }
    let screen = screen(528, 792, false);
    let panel = Panel {
        ssd: false,
        ultra_x4: false,
        inverted: false,
        absolute: true,
        direct: true,
    };
    let run = |scratch: &mut Why, fail: &'static str, damaged: bool| {
        let mut out = Display {
            fail,
            ..Display::default()
        };
        let mut background = Background::Page { invert: false };
        if false {
            // Name the type of the cover that this test does not have.
            background = Background::Cover {
                original: header(1, 1, 1, false),
                reopen: || Err::<Rows, _>(Refused),
            };
        }
        let result = composite(
            screen,
            &panel,
            background,
            Overlay::Alpha,
            scratch,
            &mut out,
            |frame, scratch| {
                scratch.because(Reason::Unreadable);
                for y in 0..792 {
                    frame.pixel(0, y, 0, scratch)?;
                }
                if damaged {
                    Err(Refused)
                } else {
                    Ok(())
                }
            },
        );
        (result, out.events)
    };
    let shown = "pass1 install direct lsb pass2 msb gray drop ";
    let mut missing = Why::default();
    assert_eq!(
        run(&mut missing, "missing", false),
        (Err(Refused), String::new())
    );
    assert_eq!(missing.why, Reason::Page);
    assert!(missing.heap.sizes.is_empty());
    let mut plenty = Why::default();
    assert_eq!(
        run(&mut plenty, "", false),
        (Ok(()), format!("copy {shown}"))
    );
    // 33 blocks fit in the memory of the whole panel, and hold all of it.
    assert_eq!(
        plenty.heap.sizes.iter().sum::<usize>(),
        33 * 16 * 198 + 792 / 8
    );
    // One block is refused: the whole panel is tried after the blocks are free.
    let mut short = Why::default();
    short.heap.fail = 20;
    assert_eq!(
        run(&mut short, "", false),
        (Ok(()), format!("copy {shown}"))
    );
    // The place table is refused: also the whole panel.
    let mut table = Why::default();
    table.heap.fail = 34;
    assert_eq!(
        run(&mut table, "", false),
        (Ok(()), format!("copy {shown}"))
    );
    assert!(table.heap.sizes.len() > plenty.heap.sizes.len());
    let mut none = Why {
        limit: 3000,
        ..Why::default()
    };
    assert_eq!(run(&mut none, "", false), (Err(Refused), String::new()));
    assert_eq!(none.why, Reason::Memory);
    for (fail, damaged, why) in [
        ("", true, Reason::Unreadable),
        ("copy", false, Reason::Page),
        ("install", false, Reason::Memory),
        ("direct", false, Reason::Panel),
    ] {
        let mut scratch = Why::default();
        assert!(run(&mut scratch, fail, damaged).0.is_err());
        assert_eq!(scratch.why, why);
    }
}

impl Buffered for Display {
    fn blank(&mut self) {
        self.events.push_str("blank ");
    }
    fn clean(&mut self) {
        self.events.push_str("clean ");
    }
    fn clean_before_absolute(&mut self) {
        self.events.push_str("metalio ");
    }
    fn clear(&mut self, white: bool) {
        self.events
            .push_str(if white { "white " } else { "black " });
    }
    fn invert(&mut self) {
        self.events.push_str("invert ");
    }
    fn store_bw(&mut self) -> bool {
        self.record("store").is_ok()
    }
    fn restore_bw(&mut self) {
        self.events.push_str("restore ");
    }
    fn mode(&mut self, p: Plane) {
        self.events.push_str(match p {
            Plane::Bw => "bw ",
            Plane::Lsb => "low ",
            Plane::Msb => "high ",
        });
    }
    fn rewind_bitmap(&mut self) -> Paint {
        self.record("rewind")
    }
    fn rewind_cover(&mut self) -> Paint {
        self.record("cover")
    }
    fn draw_cover(&mut self) -> Paint {
        self.record("underlay")
    }
    fn draw(&mut self, p: Plane) -> Paint {
        self.record(match p {
            Plane::Bw => "draw",
            Plane::Lsb => "first",
            Plane::Msb => "second",
        })
    }
}

#[test]
fn keep_buffered_base_on_pass_failure() {
    let mut screen = screen(48, 80, false);
    let run = |layer, cover, base, fail| {
        let mut out = Display {
            fail,
            ..Display::default()
        };
        let result = buffered(&mut out, screen, layer, cover, base);
        (result, out.events)
    };
    let regular = Layer::Regular { gray: true };
    let png = Layer::Png { over_cover: false };
    let plain = Layer::Bitmap {
        gray: true,
        clean_first: true,
    };
    for (layer,cover,base,fail,ok,events) in [
        (plain,false,Base::Half,"store",true,"blank white draw store clean "),
        (plain,false,Base::Half,"second",true,"blank white draw store base rewind black low first lsb rewind black high second bw restore "),
        (regular,false,Base::Direct,"draw",true,"draw clean "),
        (regular,false,Base::Direct,"direct",true,"draw metalio direct "),
        (regular,true,Base::Absolute,"cover",true,"draw metalio absolute rewind cover bw "),
        (regular,true,Base::Absolute,"underlay",true,"draw metalio absolute rewind cover white low underlay bw "),
        (png,false,Base::Direct,"direct",false,"draw direct "),
        (png,false,Base::Direct,"first",true,"draw direct low first bw "),
        (Layer::Png{over_cover:true},true,Base::Absolute,"second",true,
            "draw metalio absolute cover white low underlay first lsb cover white high underlay second bw "),
        (Layer::Alpha,false,Base::Half,"draw",false,"draw "),
        (Layer::Alpha,false,Base::Half,"",true,"draw store base black low first lsb black high second msb gray bw restore "),
        (Layer::Alpha,false,Base::Absolute,"",true,"draw metalio absolute low first lsb high second msb gray bw "),
    ] {
        assert_eq!(run(layer,cover,base,fail),(if ok {Ok(())} else {Err(Refused)},events.to_owned()));
    }
    screen.filter = Filter::Inverted;
    let mut out = Display::default();
    buffered(&mut out, screen, plain, false, Base::Absolute).unwrap();
    assert_eq!(out.events, "blank white draw invert clean ");
}

#[test]
fn admitted_cover_cannot_reuse_page() {
    let screen = screen(48, 80, false);
    for admitted in [false, true] {
        for overlay in [false, true] {
            for failed in [false, true] {
                let trace = RefCell::new(String::new());
                let result = band_cover(
                    &mut (),
                    admitted.then_some(()),
                    overlay,
                    |_| trace.borrow_mut().push('R'),
                    |_, _| {
                        trace.borrow_mut().push('O');
                        Err(Refused)
                    },
                    |_, _, pass| {
                        if pass == BitmapPass::Standalone {
                            trace.borrow_mut().push('B');
                        }
                        trace.borrow_mut().push('C');
                        if failed {
                            Err(Refused)
                        } else {
                            Ok(())
                        }
                    },
                );
                assert_eq!(
                    trace.into_inner(),
                    if !admitted {
                        ""
                    } else if overlay {
                        "ROC"
                    } else {
                        "BC"
                    }
                );
                assert_eq!(
                    result,
                    if !admitted || (!overlay && failed) {
                        Cover::Unavailable
                    } else if failed {
                        Cover::Default
                    } else {
                        Cover::Shown
                    }
                );
            }
        }
    }
    for (absolute, direct, mode) in [
        (true, true, Base::Direct),
        (true, false, Base::Absolute),
        (false, false, Base::Half),
    ] {
        let panel = Panel {
            absolute,
            direct,
            ultra_x4: false,
            ssd: false,
            inverted: false,
        };
        assert_eq!(panel.buffered_base(), mode);
        let mut out = Display {
            fail: "rewind",
            ..Display::default()
        };
        let result = buffered_cover(&mut out, screen, true, mode, |out, gray| {
            assert_eq!(gray, mode != Base::Half);
            out.events.push_str("overlay ");
            Err(Refused)
        });
        assert_eq!(result, Cover::Default);
        assert_eq!(out.events, "white draw overlay rewind ");
    }
}

struct Card {
    trace: RefCell<String>,
    scenario: &'static str,
    original: bool,
}
impl Card {
    fn event(&self, name: &str) {
        write!(self.trace.borrow_mut(), "{name} ").unwrap();
    }
}
impl Wallpaper for Card {
    type Paths = ();
    type Output = ();
    type File = ();
    type Image<'a> = Source;
    fn parse<'a>(&self, _: &'a mut (), source: Source) -> Paint<(Source, Header, bool)>
    where
        Self::File: 'a,
    {
        match source {
            Source::Ready => self.event("probe"),
            Source::Cache => self.event("parse"),
            Source::Original { thresholds } => {
                assert_eq!(self.original, thresholds);
                self.event("retry");
            }
        }
        if self.scenario == "invalid" {
            return Err(Refused);
        }
        Ok((source, header(8, 8, 2, false), self.scenario == "ready"))
    }
    fn complete(&self, _: &Source) -> bool {
        self.scenario != "short"
    }
    fn paths(&self, _: &mut (), _: Screen, original: bool, native: bool) -> Paint<()> {
        assert_eq!(original, self.original);
        assert!(!native);
        self.event("key");
        (self.scenario != "no-key").then_some(()).ok_or(Refused)
    }
    fn exists(&self, _: &()) -> bool {
        self.event("exists");
        matches!(self.scenario, "hit" | "short" | "refuse")
    }
    fn create(&self, _: &()) -> Option<()> {
        self.event("create");
        (self.scenario != "create").then_some(())
    }
    fn convert(&self, _: &mut (), _: &mut (), crop: bool, original: bool) -> bool {
        assert!(crop);
        assert_eq!(original, self.original);
        self.event("convert");
        self.scenario != "convert"
    }
    fn close(&self, _: ()) -> bool {
        self.event("close");
        self.scenario != "close"
    }
    fn rename(&self, _: &()) -> bool {
        self.event("rename");
        self.scenario != "rename"
    }
    fn remove_temp(&self, _: &()) {
        self.event("unlink");
    }
    fn cached(&self, _: &()) -> Option<()> {
        self.event("open");
        (!matches!(
            self.scenario,
            "create" | "convert" | "close" | "rename" | "missing"
        ))
        .then_some(())
    }
    fn remove_invalid(&self, _: &()) {
        self.event("remove");
    }
    fn paint(&mut self, bitmap: Source, source: Source, paths: Option<&()>) -> Paint {
        assert_eq!(bitmap, source);
        assert_eq!(source == Source::Cache, paths.is_some());
        self.event("paint");
        if self.scenario == "refuse" {
            Err(Refused)
        } else {
            Ok(())
        }
    }
}

#[test]
fn custom_cache_transaction() {
    for supported in [false, true] {
        for filter in [Filter::Inverted, Filter::Mono, Filter::None] {
            let screen = Screen {
                filter,
                ..screen(8, 8, true)
            };
            for (scenario, expected) in [
                ("ready", "probe paint "),
                ("invalid", "probe "),
                ("no-key", "probe key retry paint "),
                ("hit", "probe key exists open parse paint "),
                ("refuse", "probe key exists open parse paint "),
                ("short", "probe key exists open parse remove retry paint "),
                (
                    "cold",
                    "probe key exists create convert close rename open parse paint ",
                ),
                (
                    "missing",
                    "probe key exists create convert close rename open retry paint ",
                ),
                ("create", "probe key exists create unlink open retry paint "),
                (
                    "convert",
                    "probe key exists create convert close unlink open retry paint ",
                ),
                (
                    "close",
                    "probe key exists create convert close unlink open retry paint ",
                ),
                (
                    "rename",
                    "probe key exists create convert close rename unlink open retry paint ",
                ),
            ] {
                let mut card = Card {
                    trace: RefCell::default(),
                    scenario,
                    original: supported && filter == Filter::None,
                };
                assert_eq!(
                    custom(&mut card, &mut (), screen, supported).is_err(),
                    matches!(scenario, "invalid" | "refuse")
                );
                assert_eq!(card.trace.into_inner(), expected);
            }
        }
    }
}

#[test]
fn selected_art_on_page_and_cover() {
    let mut panel = Panel {
        ssd: true,
        ultra_x4: false,
        inverted: false,
        absolute: true,
        direct: false,
    };
    let screen = screen(64, 80, true);
    let trace = RefCell::default();
    let original = header(45, 123, 2, false);
    let reopen = || {
        Ok(Rows {
            h: original,
            at: 0,
            fail: -1,
            trace: &trace,
        })
    };
    let mut heap = Heap::default();
    let mut display = Display::default();
    let negative = Screen {
        filter: Filter::Inverted,
        ..screen
    };
    bitmap(
        BitmapPass::Standalone,
        negative,
        &panel,
        original,
        &mut heap,
        reopen,
        &mut display,
    )
    .unwrap();
    assert_eq!(display.installed, Some((false, true)));
    assert_eq!(display.events, "blank install half drop ");
    panel.inverted = true;
    assert!(bitmap(
        BitmapPass::OverlayFallback,
        screen,
        &panel,
        original,
        &mut heap,
        panic_reopen,
        &mut display
    )
    .is_err());
    panel.inverted = false;
    let mut io = PngIo {
        bytes: include_bytes!("../page_image_pin/fixtures/tiny.png"),
        target: None,
        events: vec![],
    };
    let png = unsafe { Png::probe(screen, &io.services()) }.unwrap();
    for page in [false, true] {
        for art in [
            Overlay::Png(&png),
            Overlay::Alpha,
            Overlay::Regular { gray: false },
        ] {
            let bed = if page {
                Background::Page { invert: true }
            } else {
                Background::Cover { original, reopen }
            };
            let mut out = Display::default();
            let mono = page && matches!(art, Overlay::Regular { gray: false });
            let paint = |frame: &mut Frame, heap: &mut Heap| match &art {
                Overlay::Png(png) => unsafe {
                    png.decode(&io.services(), Destination::Dense(frame), heap)
                },
                Overlay::Alpha => {
                    let mut file = File {
                        bytes: bgra(16, 6, 1),
                        at: 0,
                        trace: &trace,
                    };
                    let mut a = alpha(&mut file, heap)?.unwrap();
                    frame.alpha(screen, &mut a, heap)
                }
                Overlay::Regular { .. } => {
                    let h = header(90, 50, 1, false);
                    frame.regular(
                        screen,
                        h,
                        &mut Rows {
                            h,
                            at: 0,
                            fail: -1,
                            trace: &trace,
                        },
                        heap,
                    )
                }
            };
            composite(screen, &panel, bed, art, &mut heap, &mut out, paint).unwrap();
            assert_eq!(out.installed, Some((true, page)));
            let prefix = if page { "prepare " } else { "" };
            let body = if mono {
                "install half drop "
            } else {
                "pass1 install absolute lsb pass2 msb gray drop "
            };
            assert_eq!(out.events, format!("{prefix}{body}"));
        }
    }
}

fn panic_reopen() -> Paint<Rows<'static>> {
    panic!("reopened a refused source")
}

#[test]
fn resident_edges_and_last_band() {
    for (w, h) in [(480, 800), (800, 480), (528, 792), (792, 528)] {
        let screen = screen(w, h, false);
        let mut heap = Heap::default();
        let mut frame = Frame::overlay(screen).unwrap();
        frame.pixel(w - 1, h - 1, 0, &mut heap).unwrap();
        let mut band = vec![0; (w / 8 * 8) as usize];
        let mut output = target(&mut band, w, h, 0);
        output.rows = 8;
        output.origin = h - 8;
        unsafe { frame.paint(output, None, false, false) }.unwrap();
        assert_eq!(band.pop(), Some(0xfe));
        assert!(band.iter().all(|b| *b == 255));
        let header = header(w, h, 1, true);
        let trace = RefCell::default();
        heap.sizes.clear();
        let frame = Frame::plain(screen, header, &mut heap, || {
            Ok(Rows {
                h: header,
                at: 0,
                fail: -1,
                trace: &trace,
            })
        })
        .unwrap();
        assert_eq!(heap.sizes.pop(), Some(header.row_bytes));
        assert_eq!(heap.sizes.iter().sum::<usize>(), (w * h / 4) as usize);
        assert!(heap.sizes.iter().all(|&n| n <= 8192));
        drop(frame);
    }
    assert!(Frame::overlay(screen(800, 800, false)).is_err());
}

#[test]
fn alpha_plane_bits() {
    let trace = RefCell::default();
    let mut bytes = bgra(4, -1, 254);
    for (pixel, level) in bytes[54..]
        .as_chunks_mut::<4>()
        .0
        .iter_mut()
        .zip([0, 85, 170, 255])
    {
        pixel[..3].fill(level);
    }
    let mut file = File {
        bytes,
        at: 0,
        trace: &trace,
    };
    let mut a = alpha(&mut file, &mut Heap::default()).unwrap().unwrap();
    for (plane, absolute, bits) in [
        (Plane::Bw, false, "1110"),
        (Plane::Lsb, true, "1010"),
        (Plane::Msb, true, "1100"),
        (Plane::Lsb, false, "-0--"),
        (Plane::Msb, false, "-00-"),
    ] {
        let mut actual = *b"----";
        a.draw(screen(4, 1, false), plane, absolute, |x, _, black| {
            actual[x as usize] = if black { b'1' } else { b'0' }
        })
        .unwrap();
        assert_eq!(actual.as_slice(), bits.as_bytes());
    }
}

#[path = "sleep_transactions.rs"]
mod transactions;
