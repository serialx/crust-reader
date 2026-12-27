use super::*;
use files::{Cycle, Kind};
use std::{cell::Cell, ffi::CStr, rc::Rc};
const W: i32 = 96;
const H: i32 = 128;

struct Sd {
    trace: Rc<RefCell<String>>,
    case: &'static str,
    overlay: Vec<u8>,
    cached: Cell<bool>,
    hash: u64,
}
struct Handle {
    trace: Rc<RefCell<String>>,
    name: String,
    data: Vec<u8>,
    at: usize,
    fault: bool,
    broken: bool,
    png: PngIo,
}
impl Drop for Handle {
    fn drop(&mut self) {
        write!(self.trace.borrow_mut(), "close {} ", self.name).unwrap();
    }
}
impl files::File for Handle {
    fn is_directory(&self) -> bool {
        false
    }
    fn next(&mut self) -> Option<Self> {
        unreachable!()
    }
    fn get_name(&self, _: &mut [u8]) {
        unreachable!()
    }
    fn parse_bitmap(&mut self) -> bool {
        unreachable!()
    }
    fn seek_start(&mut self) -> bool {
        unreachable!()
    }
    fn read(&mut self, _: &mut [u8]) -> usize {
        unreachable!()
    }
}
impl Input for Handle {
    fn seek(&mut self, n: u32) -> bool {
        self.at = n as usize;
        write!(self.trace.borrow_mut(), "s{n}").unwrap();
        true
    }
    fn skip(&mut self, n: u32) {
        self.at += n as usize;
    }
    fn byte(&mut self) -> Option<u8> {
        self.at += 1;
        self.data.get(self.at - 1).copied()
    }
    fn read(&mut self, row: &mut [u8]) -> usize {
        write!(self.trace.borrow_mut(), "r{}", self.at).unwrap();
        row.copy_from_slice(&self.data[self.at..self.at + row.len()]);
        self.at += row.len();
        row.len()
    }
}
impl Bitmap for Handle {
    fn header(&self) -> Header {
        header(W, H, 2, false)
    }
    fn seek_undithered(&mut self, n: i32) -> Paint {
        write!(self.trace.borrow_mut(), "seek{n} ").unwrap();
        self.at = n as usize;
        Ok(())
    }
    fn next(&mut self, row: &mut [u8], _: &mut [u8]) -> Paint {
        write!(self.trace.borrow_mut(), "r{}", self.at).unwrap();
        if self.fault && self.at == 3 {
            return Err(Refused);
        }
        for (i, v) in row.iter_mut().enumerate() {
            *v = (((i / 6 + self.at / 32) % 4) * 85) as u8;
        }
        self.at += 1;
        Ok(())
    }
}
impl Picture for Handle {
    fn parse(&mut self, _: Source) -> Paint<bool> {
        self.trace.borrow_mut().push_str("parse ");
        if self.broken {
            return Err(Refused);
        }
        Ok(self.name != "/sleep.bmp")
    }
    fn complete(&self) -> bool {
        true
    }
    fn release_probe(&mut self) {}
    fn identity(&self) -> (usize, u32) {
        (36918, 17)
    }
}
impl files::Files for Sd {
    type File = Handle;
    fn open(&self, path: &CStr) -> Option<Handle> {
        let name = path.to_str().unwrap();
        write!(self.trace.borrow_mut(), "open {name} ").unwrap();
        let present = match name {
            "/sleep-overlay.png" => self.case == "png",
            "/sleep-overlay.bmp" => matches!(self.case, "overlay" | "both"),
            "/sleep.bmp" => matches!(self.case, "custom" | "hit" | "write"),
            "/cover.bmp" => self.case != "missing",
            _ => name.starts_with("/.crosspoint/sleep_") && self.cached.get(),
        };
        present.then(|| Handle {
            trace: self.trace.clone(),
            name: name.into(),
            data: self.overlay.clone(),
            at: 0,
            fault: self.case == "fault",
            broken: self.case == "broken",
            png: png_input(),
        })
    }
    fn scratch(&self, n: usize) -> Option<Vec<u8>> {
        Some(vec![0; n])
    }
    fn cycle(&self, _: Kind) -> Cycle {
        unreachable!()
    }
    fn random(&self, _: u32) -> u32 {
        unreachable!()
    }
    fn save(&self, _: Kind, _: Cycle) {
        panic!("root files must leave history untouched")
    }
    fn delay_ms(&self, _: u32) {
        unreachable!()
    }
}
unsafe impl Storage for Sd {
    type Output = String;
    fn hash(&self, key: &[u8]) -> u64 {
        assert_eq!(key, b"/sleep.bmp|36918|17|96x128|f|t_lv004488ff");
        self.hash
    }
    fn gray_tag(&self) -> &str {
        "_lv004488ff"
    }
    fn exists(&self, path: &CStr) -> bool {
        write!(
            self.trace.borrow_mut(),
            "exists {} ",
            path.to_str().unwrap()
        )
        .unwrap();
        (self.case == "png" && path == c"/sleep-overlay.png")
            || self.cached.get() && path.to_bytes().ends_with(b".bmp")
    }
    fn create(&self, path: &CStr) -> Option<String> {
        let name = path.to_str().unwrap();
        write!(self.trace.borrow_mut(), "create {name} ").unwrap();
        (self.case != "write").then(|| name.into())
    }
    fn convert(&self, _: &mut Handle, _: &mut String, crop: bool, original: bool) -> bool {
        assert!(!crop && original);
        self.trace.borrow_mut().push_str("convert ");
        true
    }
    fn close(&self, name: String) -> bool {
        write!(self.trace.borrow_mut(), "close {name} ").unwrap();
        true
    }
    fn rename(&self, from: &CStr, to: &CStr) -> bool {
        write!(
            self.trace.borrow_mut(),
            "rename {} {} ",
            from.to_str().unwrap(),
            to.to_str().unwrap()
        )
        .unwrap();
        self.cached.set(true);
        true
    }
    fn remove(&self, path: &CStr) {
        write!(
            self.trace.borrow_mut(),
            "remove {} ",
            path.to_str().unwrap()
        )
        .unwrap();
    }
    fn png(&self, file: &mut Handle) -> Paint<png::Callbacks> {
        Ok(file.png.services())
    }
}
struct PanelTrace {
    trace: Rc<RefCell<String>>,
    bytes: String,
}
impl Transfer for PanelTrace {
    fn half(&mut self) {
        unreachable!()
    }
    fn base(&mut self, b: Base) -> bool {
        assert_eq!(b, Base::Absolute);
        true
    }
    fn copy(&mut self, _: Plane) {}
    fn display_gray(&mut self) {}
}
impl Bands for PanelTrace {
    fn blank(&mut self) {
        self.trace.borrow_mut().push_str("blank ");
    }
    fn has_background(&self) -> bool {
        true
    }
    fn prepare_background(&mut self) -> Paint {
        Ok(())
    }
    fn reset_background(&mut self) {
        self.trace.borrow_mut().push_str("reset ");
    }
    fn copy_background(&mut self, frame: &mut Frame, invert: bool) -> Paint {
        // The page that install() lends to a sparse frame.
        let page = vec![0x5a; (W * H / 8) as usize];
        frame.background(3, 0, W as usize / 8, &page, invert);
        Ok(())
    }
    fn pass(&mut self, _: Plane) {}
    fn install(&mut self, f: &Frame, absolute: bool, invert: bool) -> Paint {
        assert!(self.bytes.is_empty());
        for mode in 0..=2 {
            let mut plane = vec![0; (W * H / 8) as usize];
            let bg = vec![0x5a; plane.len()];
            unsafe { f.paint(target(&mut plane, W, H, mode), Some(&bg), invert, absolute) }?;
            for b in plane {
                write!(self.bytes, "{b:02x}").unwrap();
            }
        }
        Ok(())
    }
    fn uninstall(&mut self) {}
}

pub fn compare<'a>(lines: &mut impl Iterator<Item = &'a str>, overlay: Vec<u8>, hash: u64) {
    let mut plain = String::new();
    let mut overlaid = String::new();
    for case in [
        "custom", "hit", "write", "cover", "overlay", "both", "plain", "broken", "missing", "fault",
    ] {
        let native = lines.next().unwrap();
        let mut allocations = 0;
        for fail in 0..=32 {
            if fail > allocations {
                break;
            }
            let trace = Rc::new(RefCell::new(format!("{case} ")));
            let card = Sd {
                case,
                overlay: overlay.clone(),
                cached: Cell::new(case == "hit"),
                hash,
                trace: trace.clone(),
            };
            let mut out = PanelTrace {
                trace: trace.clone(),
                bytes: String::new(),
            };
            let mut heap = Heap {
                fail,
                ..Heap::default()
            };
            let mut art = Artwork {
                card: &card,
                out: &mut out,
                scratch: &mut heap,
                panel: &Panel {
                    ssd: true,
                    absolute: true,
                    direct: false,
                    ultra_x4: false,
                    inverted: false,
                },
                screen: screen(W, H, false),
            };
            let ok = match case {
                "custom" | "hit" | "write" => art.wallpaper(),
                "overlay" => art.page_overlay(false),
                _ => {
                    art.draw_cover(c"/cover.bmp", matches!(case, "both" | "plain")) == Cover::Shown
                }
            };
            if fail == 0 {
                if case == "cover" {
                    plain = out.bytes.clone();
                }
                if case == "overlay" {
                    overlaid = out.bytes.clone();
                }
                allocations = heap.sizes.len();
                assert!(allocations <= 32);
                let report = format!(
                    "{}{} {}\n",
                    trace.borrow(),
                    if ok { "ok" } else { "err" },
                    out.bytes
                );
                if native != report {
                    let n = native
                        .bytes()
                        .zip(report.bytes())
                        .take_while(|(a, b)| a == b)
                        .count();
                    panic!(
                        "{case} at {n}: native {:?} Rust {:?}",
                        native
                            .get(n..)
                            .map(|s| s.chars().take(90).collect::<String>()),
                        report
                            .get(n..)
                            .map(|s| s.chars().take(90).collect::<String>())
                    );
                }
            } else if ok && case == "overlay" {
                // A refused block moves the overlay to the whole panel, with the same bytes.
                assert_eq!(out.bytes, overlaid);
            } else if ok {
                assert_eq!(case, "both");
                assert_eq!(out.bytes, plain);
            } else {
                assert!(out.bytes.is_empty());
            }
        }
    }
}

fn png_input() -> PngIo {
    PngIo {
        bytes: include_bytes!("../plugin_picker_layout/fixtures/picker.png"),
        target: None,
        events: Vec::new(),
    }
}
const ABSOLUTE: Panel = Panel {
    ssd: true,
    absolute: true,
    direct: false,
    inverted: false,
    ultra_x4: false,
};
#[test]
fn png_reopens_after_dimensions_and_matches_three_native_passes() {
    let trace = Rc::new(RefCell::default());
    let card = Sd {
        trace: trace.clone(),
        case: "png",
        overlay: Vec::new(),
        hash: 0,
        cached: Cell::new(false),
    };
    let screen = screen(W, H, false);
    let mut io = png_input();
    let png = unsafe { Png::probe(screen, &io.services()) }.unwrap();
    let mut expected = String::new();
    for mode in 0..3 {
        let mut direct = vec![0x5a; (W * H / 8) as usize];
        io.target = Some(target(&mut direct, W, H, mode));
        unsafe { png.buffered(&io.services()) }.unwrap();
        for b in direct {
            write!(expected, "{b:02x}").unwrap();
        }
    }
    let mut out = PanelTrace {
        trace: trace.clone(),
        bytes: String::new(),
    };
    let mut heap = Heap::default();
    let mut art = Artwork {
        card: &card,
        screen,
        panel: &ABSOLUTE,
        out: &mut out,
        scratch: &mut heap,
    };
    assert!(art.page_overlay(false));
    assert_eq!(out.bytes, expected);
    assert_eq!(trace.borrow().as_str(),"open /sleep-overlay.bmp exists /sleep-overlay.png open /sleep-overlay.png close /sleep-overlay.png open /sleep-overlay.png close /sleep-overlay.png ");
}

/// The page or an allocation is refused after a full-panel picture filled its
/// blocks. Then nothing reaches the panel, and the message names the picture.
#[test]
fn refusals_after_settling_leave_the_picture_out() {
    #[derive(Default)]
    struct Log {
        heap: Heap,
        why: Reason,
        lines: Vec<(Option<String>, Reason)>,
    }
    impl Scratch for Log {
        fn admit(&mut self, len: usize) -> Paint {
            self.heap.admit(len)
        }
        fn because(&mut self, why: Reason) {
            self.why = why;
        }
        fn left_out(&mut self, path: Option<&CStr>) {
            // As sleep_device::Scratch: a missing file and a second summary write no line.
            let why = std::mem::take(&mut self.why);
            let path: Option<String> = path.map(|p| p.to_str().unwrap().into());
            if path.is_some() && why != Reason::Missing || path.is_none() && self.lines.is_empty() {
                self.lines.push((path, why));
            }
        }
    }
    let card = Sd {
        trace: Rc::default(),
        case: "overlay",
        overlay: bgra(528, 792, 1),
        hash: 0,
        cached: Cell::new(false),
    };
    let run = |refused: &'static str, fail: usize| {
        let mut out = Display {
            fail: refused,
            ..Display::default()
        };
        let mut log = Log::default();
        log.heap.fail = fail;
        let shown = Artwork {
            card: &card,
            screen: screen(528, 792, false),
            panel: &ABSOLUTE,
            out: &mut out,
            scratch: &mut log,
        }
        .page_overlay(false);
        (shown, out.events, log)
    };
    let (shown, events, log) = run("", 0);
    assert!(shown && log.lines.is_empty());
    assert!(events.starts_with("copy pass1 install "), "{events}");
    // The last allocation is the row buffer, after the page was copied.
    let last = log.heap.sizes.len();
    assert_eq!(log.heap.sizes[last - 1], 528 * 4);
    for (refused, fail, why) in [("copy", 0, Reason::Page), ("", last, Reason::Memory)] {
        let (shown, events, log) = run(refused, fail);
        assert!(!shown);
        assert_eq!(events, "copy ");
        assert_eq!(log.lines, [(Some("/sleep-overlay.bmp".into()), why)]);
    }
}

impl Surface<Handle> for Display {
    fn foreground<'a>(
        &'a mut self,
        source: Foreground<'a, Handle>,
        gray: bool,
    ) -> impl Buffered + 'a
    where
        Handle: 'a,
    {
        match source {
            Foreground::Png(path, png) => {
                assert_eq!(path, c"/sleep-overlay.png");
                assert!(!gray);
                drop(png);
            }
            Foreground::Alpha(mut pixels) => {
                assert!(gray);
                pixels
                    .draw(screen(W, H, false), Plane::Bw, false, |_, _, _| {})
                    .unwrap();
            }
            Foreground::Regular(file) => assert!(file.header().gray),
        }
        Display::default()
    }
}
impl Framebuffer<Handle> for Display {
    fn bitmap<'a>(&'a mut self, file: &'a mut Handle) -> impl Buffered + Surface<Handle> + 'a
    where
        Handle: 'a,
    {
        assert!(file.header().gray);
        Display::default()
    }
}
#[test]
fn buffered_sources_stay_open_until_overlay_finishes() {
    for case in ["missing", "both", "plain", "png", "hit"] {
        let trace = Rc::new(RefCell::default());
        let card = Sd {
            trace: trace.clone(),
            case,
            overlay: bgra(W, H, 128),
            hash: 0,
            cached: Cell::new(case == "hit"),
        };
        let mut out = Display::default();
        let mut heap = Heap::default();
        let mut art = Artwork {
            card: &card,
            screen: screen(W, H, false),
            panel: &ABSOLUTE,
            out: &mut out,
            scratch: &mut heap,
        };
        match case {
            "png" => assert!(art.buffered_overlay()),
            "hit" => assert!(art.buffered_wallpaper()),
            "missing" => assert_eq!(art.buffered_book(c"/cover.bmp", true), Cover::Unavailable),
            _ => {
                assert_eq!(art.buffered_book(c"/cover.bmp", true), Cover::Shown);
                assert!(trace.borrow().ends_with("close /cover.bmp "));
                assert_eq!(trace.borrow().matches("open /cover.bmp ").count(), 1);
            }
        }
    }
}

#[test]
fn cache_key_preserves_bytes_and_native_limits() {
    let mut name = b"/.sleep/".to_vec();
    name.extend([0xff; 255]);
    name.push(0);
    let path = CStr::from_bytes_with_nul(&name).unwrap();
    let screen = screen(480, 800, true);
    for original in [true, false] {
        for native in [true, false] {
            let paths = Paths::make(path, (12, 34), screen, original, native, "_tag", |key| {
                let mut expected = path.to_bytes().to_vec();
                expected.extend_from_slice(b"|12|34|480x800|c");
                if original {
                    expected.extend_from_slice(b"|t_tag");
                }
                if native {
                    expected.extend_from_slice(b"|n");
                }
                assert_eq!(key, expected);
                u64::MAX
            })
            .unwrap();
            assert_eq!(
                paths.final_name(),
                c"/.crosspoint/sleep_18446744073709551615.bmp"
            );
            assert_eq!(
                paths.temporary(),
                c"/.crosspoint/sleep_18446744073709551615.bmp.tmp"
            );
        }
    }
    name.insert(8, 0xff);
    let path = CStr::from_bytes_with_nul(&name).unwrap();
    assert!(Paths::make(path, (0, 0), screen, false, false, "", |_| unreachable!()).is_err());
}
