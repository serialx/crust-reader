//! Compare resource order with the native implementation while it still ships.
use std::{
    cell::{Cell, RefCell},
    ffi::CStr,
    fs,
    path::PathBuf,
    process::{Command, Stdio},
};
use xp_ui::boot::{sleep, sleep_plan, SleepPlan};

#[allow(dead_code, unexpected_cfgs)]
#[path = "../../rust/crates/xp-ffi/src/app/sleep.rs"]
mod entry;
#[path = "../../rust/crates/xp-ui/src/boot/sleep_files.rs"]
mod files;
#[path = "../../rust/crates/xp-ffi/src/hal/display.rs"]
mod hal;
use sleep::{Capture, Cover, Host, Inputs, Recipe, Rows, Source};
use xp_ui::{
    boot::view,
    scene::{Command as Draw, Kind, Rect},
};

thread_local! {
    static TRACE: RefCell<String> = const { RefCell::new(String::new()) };
}
fn event(name: &str) {
    TRACE.with_borrow_mut(|trace| {
        trace.push_str(name);
        trace.push(' ');
    });
}

type Page = Rows<Saved>;

struct ReaderPage;
impl Drop for ReaderPage {
    fn drop(&mut self) {
        event("end-page");
    }
}

struct Pixels([u8; 3]);
impl Drop for Pixels {
    fn drop(&mut self) {
        event("release-pixels");
    }
}

struct Saved {
    capture: Capture,
    changed: bool,
    fail: bool,
    second_failure: bool,
    opens: usize,
    status: [u8; 3],
}

impl Drop for Saved {
    fn drop(&mut self) {
        event("release");
    }
}

impl Recipe for Saved {
    type Pixels = Pixels;

    fn rebuild(&mut self) -> Option<Pixels> {
        event("prepare");
        self.opens += 1;
        let actual = if self.changed { 2 } else { 1 };
        if !self.capture.accepts_generation(1, actual)
            || self.fail
            || (self.second_failure && self.opens == 2)
        {
            return None;
        }
        Some(Pixels(self.status))
    }

    fn band(pixels: &mut Pixels, first: i32, count: i32) -> Option<&[u8]> {
        pixels.0.get(first as usize..(first + count) as usize)
    }
}

fn paint(rows: &mut Page) {
    assert_eq!(rows.band(0, 2).unwrap(), [12, 51]);
    assert_eq!(rows.band(2, 1).unwrap(), [3]);
    event("bands");
}

struct Guard;
impl Drop for Guard {
    fn drop(&mut self) {
        event("unlock");
    }
}
struct Park;
impl Drop for Park {
    fn drop(&mut self) {
        event("swap");
    }
}
type Standby = entry::Standby<(), Park>;

struct Fake<'a> {
    flags: &'a str,
    inputs: Inputs,
    entering: bool,
    published: Cell<Option<Source>>,
    page: Cell<Option<ReaderPage>>,
    reserves: Cell<usize>,
}
impl Fake<'_> {
    fn layout(&self) -> view::Layout {
        let panel = self.panel();
        let (w, h) = ((panel.stride * 8) as i16, panel.height as i16);
        let (w, h) = if self.has("landscape") {
            (w, h)
        } else {
            (h, w)
        };
        view::Layout {
            screen: Rect { x: 0, y: 0, w, h },
            line_height: 12,
            ..Default::default()
        }
    }
    fn moon_position(&self) {
        let mut commands = [Draw::default()];
        let view = entry::Boot::Moon {
            bottom: if self.has("landscape") { 5 } else { 1 },
            left: 2,
            radius: if self.has("rounded") { 19 } else { 0 },
        };
        let rect = view
            .build(self.layout(), &mut commands, |_, _, _| unreachable!())
            .unwrap()
            .commands[0]
            .rect;
        event(&format!("moon-{}-{}", rect.x, rect.y));
    }
    fn has(&self, name: &str) -> bool {
        self.flags.split(',').any(|s| s == name)
    }
}
struct Frame<'a>(&'a Fake<'a>);
struct File {
    short: bool,
    close: bool,
}
impl sleep::FrameFile for File {
    fn write(&mut self, bytes: &[u8]) -> usize {
        event(&format!("write-{}-{}", bytes.len(), bytes[0]));
        if self.short {
            0
        } else {
            bytes.len()
        }
    }
    fn close(self) -> bool {
        event("close");
        self.close
    }
}
impl sleep::Moon for Frame<'_> {
    fn logical_band(&mut self, first: usize, count: usize) -> Option<&[u8]> {
        if first != 0 && self.0.has("band") {
            return None;
        }
        static FULL: [u8; 8000] = [33; 8000];
        static TAIL: [u8; 8000] = [22; 8000];
        let bytes = if first == 0 { &FULL } else { &TAIL };
        bytes.get(..self.0.panel().stride * count)
    }
}
impl Drop for Frame<'_> {
    fn drop(&mut self) {
        event("uninstall");
    }
}
// One custom image exercises delay and default refresh order for every
// plan. reader_store_parity compares the complete directory and save traces.
enum Entry {
    Directory(bool),
    Bitmap,
}
impl files::File for Entry {
    fn is_directory(&self) -> bool {
        matches!(self, Self::Directory(_))
    }
    fn next(&mut self) -> Option<Self> {
        let Self::Directory(available) = self else {
            panic!()
        };
        std::mem::take(available).then_some(Self::Bitmap)
    }
    fn get_name(&self, name: &mut [u8]) {
        name[..6].copy_from_slice(b"a.bmp\0");
    }
    fn parse_bitmap(&mut self) -> bool {
        true
    }
    fn seek_start(&mut self) -> bool {
        panic!("unexpected PNG")
    }
    fn read(&mut self, _: &mut [u8]) -> usize {
        panic!("unexpected PNG")
    }
}
impl files::Files for Fake<'_> {
    type File = Entry;
    fn open(&self, path: &CStr) -> Option<Entry> {
        (path == c"/.sleep").then_some(Entry::Directory(true))
    }
    fn scratch(&self, bytes: usize) -> Option<Vec<u8>> {
        Some(vec![0; bytes])
    }
    fn random(&self, upper: u32) -> u32 {
        assert_eq!(upper, 1);
        0
    }
    fn cycle(&self, _: files::Kind) -> files::Cycle {
        files::Cycle { count: 0, state: 0 }
    }
    fn save(&self, _: files::Kind, _: files::Cycle) {
        event("selection-save");
    }
    fn delay_ms(&self, ms: u32) {
        event(&format!("delay-{ms}"));
    }
}

impl Host for Fake<'_> {
    type Moon<'a>
        = Frame<'a>
    where
        Self: 'a;
    type File = File;
    type Installed<'a>
        = ()
    where
        Self: 'a;
    type Recipe = Saved;
    fn transfer(&self, kind: sleep::Transfer) {
        use sleep::Transfer::*;
        unsafe extern "C" fn dispatch(
            _: *mut std::ffi::c_void,
            op: hal::Op,
            value: u32,
            off: bool,
            gray: u32,
        ) -> u32 {
            assert!(!off && gray == 0);
            event(&format!("hal-{}-{value}", op as u32));
            1
        }
        let (op, refresh) = match kind {
            Fast => (5, 2),
            GrayBaseFast => (8, 2),
            Half => (5, 1),
            Full => (5, 0),
        };
        assert!(unsafe {
            hal::xp_hal_display_refresh(
                std::ptr::null_mut(),
                dispatch,
                self.panel().x3,
                op,
                refresh,
                false,
                0,
            )
        });
    }
    fn panel(&self) -> sleep::Panel {
        let x3 = self.has("x3");
        sleep::Panel {
            stride: if x3 { 99 } else { 100 },
            height: if x3 { 528 } else { 480 },
            band_rows: 80,
            x3,
            metalio: self.has("metalio"),
        }
    }
    fn open_frame(&self) -> Option<File> {
        event("open");
        (!self.has("open")).then(|| File {
            short: self.has("short"),
            close: !self.has("close"),
        })
    }
    type ReaderPage = ReaderPage;
    type Guard = Guard;
    type Orientation = ();
    type Standby = Standby;

    fn banded(&self) -> bool {
        !self.has("buffered")
    }
    fn inputs(&self) -> Inputs {
        event("plan");
        self.inputs
    }
    fn capture_for_sleep(&self, capture: Capture) -> Option<Page> {
        if self.has("missing") {
            return None;
        }
        event(match capture {
            Capture::Quick => "quick",
            Capture::Repeat => "repeat",
            Capture::Once => "once",
        });
        if self.has("capture") || self.entering && self.has("recapture") {
            return None;
        }
        let status = [12, 51, 3]; // Clock, battery and orientation at capture.
        if self.has("fixed") || self.has("epub") && capture != Capture::Repeat {
            return Some(Page::Fixed(Pixels(status)));
        }
        if self.has("keyboard")
            && (self.has("no-receipt") || self.has("recipe-oom") || self.has("image-oom"))
        {
            return None;
        }
        let recipe = Saved {
            capture,
            changed: self.has("xtc-changed") && self.has("xtc"),
            fail: self.has("prepare"),
            second_failure: self.has("second"),
            opens: 0,
            status,
        };
        if self.has("keyboard") || self.has("list") || self.has("home") || self.has("epub") {
            return Page::prepared(recipe);
        }
        Some(Page::Repeatable {
            recipe,
            pixels: None,
        })
    }
    fn publish(&self, rows: &Page) {
        assert!(!matches!(rows, Page::Empty));
        self.published.set(Some(self.published_source(rows)));
        event("publish");
    }
    fn take_reader_page(&self) -> Option<ReaderPage> {
        self.page.take()
    }
    fn try_lock(&self) -> Option<Guard> {
        event("try");
        (!self.has("busy")).then(|| Guard)
    }
    fn displayed(&self) -> Option<Source> {
        assert!(!self.has("busy"));
        let mut current = self.published.get()?;
        if self.has("replace") {
            current.owner = std::ptr::null();
        }
        if self.has("replay") {
            current.replay = std::ptr::null();
        }
        Some(current)
    }
    fn published_source(&self, rows: &Page) -> Source {
        Source {
            owner: std::ptr::from_ref(rows).cast(),
            replay: paint as *const (),
        }
    }
    fn unpublish(&self, _: &Page) {
        self.published.set(None);
        event("unpublish");
    }
    fn normalize(&self) {
        event("normalize");
    }
    fn invert_frame(&self) {
        event("invert");
    }
    fn orientation(&self) {}
    fn restore(&self, _: ()) {
        event("restore");
    }
    fn was_reading(&self) -> bool {
        self.has("reader")
    }
    fn portrait(&self) {
        event("portrait");
    }
    fn reader_orientation(&self) {
        event("reader");
    }
    fn refresh_vcom_if_usb(&self) {
        if self.has("usb") {
            event("vcom");
        }
    }
    fn reserve(&self, standby: &mut Standby, dark: bool) -> bool {
        let attempt = self.reserves.replace(self.reserves.get() + 1);
        event(match (attempt, dark) {
            (0, true) => "dark",
            (0, false) => "light",
            (1, true) => "again-dark",
            (1, false) => "again-light",
            _ => panic!("the screen is reserved at most twice"),
        });
        standby.reserve(
            self.layout(),
            dark,
            |_, _, _| 48,
            |commands, invert| {
                assert_eq!(invert, dark);
                assert_eq!(commands.len(), 4);
                assert_eq!(commands[1].resource, view::LOGO);
                assert_eq!(commands[3].resource, view::SUBTITLE);
                let refused = self.has("reserve") || attempt == 0 && self.has("reserve-once");
                (!refused).then(|| ((), Park))
            },
        )
    }
    fn swap_reserved(&self, standby: &mut Standby) {
        standby.swap();
    }
    fn message<'a>(&'a self, rows: &'a mut Page, invert: bool) -> Option<()> {
        if self.has("message-oom") {
            return None;
        }
        let mut dest = [0; 3];
        assert!(rows.message_band(0, 3, &mut dest, invert));
        event(&format!("background-{}", dest[0]));
        if matches!(rows, Page::Empty) {
            event("white");
        } else {
            paint(rows);
            event("page");
        }
        event(if invert { "inverse-message" } else { "message" });
        Some(())
    }
    fn buffered_popup(&self, preserve: bool) {
        event(if preserve { "preserve" } else { "popup" });
    }
    fn release_fonts(&self) {
        event("fonts");
    }
    fn moon<'a>(&'a self, rows: &'a mut Page) -> Option<Frame<'a>> {
        paint(rows);
        self.moon_position();
        (!self.has("moon")).then(|| Frame(self))
    }
    fn frame_exists(&self) -> bool {
        event("exists");
        self.has("stale")
    }
    fn remove_frame(&self) {
        event("remove");
    }
    fn buffered_moon(&self) -> bool {
        self.moon_position();
        !self.has("moon")
    }
    fn blank(&self) -> Option<()> {
        let mut commands = [Draw::default()];
        let scene = entry::Boot::Blank
            .build(self.layout(), &mut commands, |_, _, _| unreachable!())
            .unwrap();
        assert_eq!(scene.commands[0].kind, Kind::Clear as u8);
        event(if self.banded() { "half-blank" } else { "blank" });
        (!self.has("blank")).then_some(())
    }
    fn buffered_default(&self) -> bool {
        event("default");
        !self.has("default")
    }
    fn custom(&self) -> bool {
        files::paint(self, files::Kind::Standard, |path| {
            event(path.to_str().unwrap());
            path == c"/.sleep/a.bmp" && !self.has("art")
        })
    }
    fn cover(&self, overlay: bool, background: Option<&mut Page>) -> Cover {
        event(if overlay { "cover-overlay" } else { "cover" });
        if self.has("cover") {
            return Cover::Unavailable;
        }
        if let Some(rows) = background.filter(|_| overlay) {
            rows.reset();
            if self.has("art") {
                return Cover::Default;
            }
        }
        Cover::Shown
    }
    fn overlay(
        &self,
        background: Option<&mut Page>,
        invert: bool,
        _: Option<&mut Standby>,
    ) -> bool {
        assert_eq!(invert, self.inputs.inverted);
        if let Some(rows) = background.filter(|r| !matches!(r, Page::Empty)) {
            event("overlay-page");
            if !self.has("art") {
                if !rows.prepare() {
                    return false;
                }
                paint(rows);
            }
        } else {
            event("overlay");
        }
        !self.has("art")
    }
}

struct Scratch(PathBuf);
impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn native(input: &str) -> String {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../..");
    let path = std::env::temp_dir().join(format!("sleep-entry-{}", std::process::id()));
    fs::create_dir(&path).unwrap();
    let dir = Scratch(path);
    let source = fs::read_to_string(root.join("test/boot_ui/parent/SleepActivity.inc")).unwrap();
    let section = |start: &str, end: &str| {
        let first = source.find(start).unwrap();
        &source[first..first + source[first..].find(end).unwrap()]
    };
    let entry = section(
        "bool captureSleepUnderlay(",
        "SleepActivity::BmpProbe SleepActivity::renderScreenReadyBmp",
    );
    let default = section(
        "void SleepActivity::renderCustomSleepScreen()",
        "void SleepActivity::renderBitmapSleepScreen",
    );
    let last = &source[source
        .find("void SleepActivity::renderLastScreenSleepScreen()")
        .unwrap()..];
    fs::write(
        dir.0.join("native.inc"),
        format!("#if 1\nnamespace {{\n{entry}{default}{last}"),
    )
    .unwrap();
    let boot = fs::read_to_string(root.join("test/boot_ui/parent/BootUiActivity.inc")).unwrap();
    let position = &boot[boot.find("static void positionMoon(").unwrap()
        ..boot.find("bool BootUiActivity::paintBootViewInto").unwrap()];
    fs::write(dir.0.join("position.inc"), position).unwrap();
    let copy = &source[source.find("  void copy(uint8_t* dest").unwrap()..];
    fs::write(
        dir.0.join("copy.inc"),
        &copy[..copy.find("  bool present(").unwrap()],
    )
    .unwrap();
    let moon = &boot[boot.find("bool BootUiActivity::presentMoonScene(").unwrap()..];
    fs::write(
        dir.0.join("save.inc"),
        &moon[moon.find("renderer.displayGrayscaleBase(").unwrap()..moon.find("\n}").unwrap()],
    )
    .unwrap();
    let rows = fs::read_to_string(root.join("lib/GfxRenderer/PresentationSource.h")).unwrap();
    fs::write(
        dir.0.join("rows.inc"),
        &rows[rows.find("struct DetachedRows {").unwrap()
            ..rows.find("struct PresentationSource {").unwrap()],
    )
    .unwrap();
    let reader =
        fs::read_to_string(root.join("src/activities/reader/RustEpubResources.cpp")).unwrap();
    let release = &reader[reader.find("void endReaderSleepPage() {").unwrap()..];
    fs::write(
        dir.0.join("release.inc"),
        &release[..release.find("\n}").unwrap() + 2],
    )
    .unwrap();
    fs::copy(
        root.join("test/boot_ui/parent/KeyboardReplay.inc"),
        dir.0.join("keyboard.inc"),
    )
    .unwrap();
    let exe = dir.0.join("native");
    assert!(Command::new("c++")
        .arg("-std=c++20")
        .arg("-I")
        .arg(root.join("rust/crates/xp-ffi/include"))
        .arg("-I")
        .arg(&dir.0)
        .arg(root.join("test/boot_ui/SleepEntry.cpp"))
        .arg("-o")
        .arg(&exe)
        .status()
        .unwrap()
        .success());
    let cases = dir.0.join("cases");
    fs::write(&cases, input).unwrap();
    let output = Command::new(exe)
        .stdin(Stdio::from(fs::File::open(cases).unwrap()))
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).unwrap()
}

fn run(flags: &str, before: Inputs, after: Inputs) -> String {
    let mut host = Fake {
        flags,
        inputs: before,
        entering: false,
        published: Cell::new(None),
        page: Cell::new((!flags.contains(",no-page,")).then(|| ReaderPage)),
        reserves: Cell::new(0),
    };
    {
        let mut previous = entry::Entry::new();
        if !host.has("bootstrap") {
            event("guard");
            previous.freeze(&host);
            if host.has("during-exit") && host.published.get().is_some() {
                previous.replay(paint);
            }
            event("exit");
            event("unlock");
        }
        event("enter");
        host.entering = true;
        host.inputs = after;
        previous.enter(&host);
    }
    if host.banded() && !host.has("bootstrap") {
        assert!(host.page.take().is_none());
    }
    drop(host);
    TRACE.take()
}

fn write_plan(input: &mut String, p: SleepPlan) {
    use std::fmt::Write;
    for value in [
        p.route,
        p.fallback,
        p.preserve_frame,
        p.invert_frame,
        p.normalize_polarity,
        p.dark_default,
        p.release_fonts,
        p.overlay_cover,
    ] {
        write!(input, " {value}").unwrap();
    }
}

#[test]
fn native_sleep_order_and_failures() {
    let faults = [
        "",
        "usb",
        "missing",
        "busy",
        "capture",
        "replace",
        "replay",
        "replace,recapture",
        "prepare",
        "fixed",
        "xtc,xtc-changed",
        "xtc,xtc-changed,replace",
        "second",
        "cover,second",
        "keyboard",
        "keyboard,prepare",
        "keyboard,recipe-oom",
        "keyboard,no-receipt",
        "keyboard,image-oom",
        "no-page",
        "no-page,capture",
        "keyboard,second",
        "keyboard,replace,recapture",
        "keyboard,busy",
        "busy,missing",
        "capture,busy",
        "during-exit",
        "during-exit,prepare",
        "during-exit,replace",
        "rounded",
        "reserve",
        "message-oom",
        "buffered,metalio",
        "blank",
        "cover",
        "art",
        "cover,art",
        "cover,art,reserve",
        "moon",
        "moon,stale",
        "moon,stale,reserve",
        "prepare,stale,reserve",
        "open",
        "short",
        "band",
        "close",
        "bootstrap",
        "replace,changed",
        "buffered",
        "buffered,usb",
        "buffered,moon",
        "buffered,blank",
        "buffered,cover,art",
        "buffered,art,default",
    ];
    let mut input = String::new();
    let mut traces = Vec::new();
    for mode in 0..=8 {
        for reader in [false, true] {
            for inverted in [false, true] {
                for (timeout, quick) in [(false, false), (true, false), (false, true), (true, true)]
                {
                    let plan = sleep_plan(mode, timeout, quick, reader, inverted);
                    let inputs = Inputs {
                        mode,
                        timeout,
                        quick_after_timeout: quick,
                        reader,
                        inverted,
                    };
                    for (fault, source, panel, orientation) in faults
                        .iter()
                        .flat_map(|&f| {
                            ["x3", "x4"]
                                .into_iter()
                                .map(move |p| (f, "", p, "portrait"))
                        })
                        .chain(
                            (if reader {
                                ["epub", "xtc", "txt"]
                            } else {
                                ["home", "list", "keyboard"]
                            })
                            .into_iter()
                            .flat_map(|source| {
                                ["x3", "x4"].into_iter().flat_map(move |panel| {
                                    ["portrait", "landscape"].into_iter().flat_map(
                                        move |orientation| {
                                            [
                                                "",
                                                "replace",
                                                "prepare",
                                                "open",
                                                "short",
                                                "close",
                                                "band",
                                                "cover",
                                                "art",
                                                "reserve",
                                                "during-exit",
                                                "xtc-changed",
                                                "usb",
                                                "second",
                                            ]
                                            .into_iter()
                                            .map(move |f| (f, source, panel, orientation))
                                        },
                                    )
                                })
                            }),
                        )
                    {
                        let flags = format!(
                            ",{fault},{source},{panel},{orientation},{},",
                            if reader { "reader" } else { "other" }
                        );
                        let before = if fault == "replace,changed" {
                            Inputs {
                                mode: 6,
                                timeout: false,
                                quick_after_timeout: false,
                                reader,
                                inverted: !inverted,
                            }
                        } else {
                            inputs
                        };
                        input.push_str(&flags);
                        write_plan(&mut input, before.plan());
                        write_plan(&mut input, plan);
                        input.push('\n');
                        traces.push(run(&flags, before, inputs));
                    }
                }
            }
        }
    }
    let expected = native(&input);
    assert_eq!(expected.lines().count(), traces.len());
    for ((case, actual), reference) in input.lines().zip(&traces).zip(expected.lines()) {
        // The native screen has no second attempt. When that fails too, all else is equal.
        assert_eq!(
            actual
                .replace("again-dark ", "")
                .replace("again-light ", ""),
            reference,
            "{case}"
        );
    }
    println!("{} paired sleep traces", traces.len());
}

#[test]
fn a_refused_screen_is_reserved_again_only_when_it_is_needed() {
    let mut shown = 0;
    for mode in 0..=8 {
        for (reader, inverted, timeout, art, panel) in (0..32).map(|bits| {
            let bit = |n: u8| bits >> n & 1 != 0;
            (
                bit(0),
                bit(1),
                bit(2),
                if bit(3) { "cover,art" } else { "" },
                if bit(4) { "x3" } else { "x4,metalio" },
            )
        }) {
            let inputs = Inputs {
                mode,
                timeout,
                quick_after_timeout: false,
                reader,
                inverted,
            };
            let trace = |fault: &str| {
                let source = if reader { "reader,xtc" } else { "other" };
                run(&format!(",{fault},{art},{panel},{source},"), inputs, inputs)
            };
            let (good, once, never) = (trace(""), trace("reserve-once"), trace("reserve"));
            let clean = if panel == "x3" {
                "hal-4-1 hal-5-1"
            } else {
                "hal-5-0"
            };
            let case = format!("{mode} {reader} {inverted} {timeout} {art}: {once}");
            let dark = inputs.plan().dark_default != 0;
            // The clean transfer after the swap shows the reserved screen.
            if good.contains(&format!("swap {clean} ")) {
                let again = if dark { "again-dark" } else { "again-light" };
                assert!(once.contains(&format!("{again} swap {clean} ")), "{case}");
                assert!(once.find("release") < once.find(again), "{case}");
                assert_eq!(once.replace(&format!("swap {clean} "), ""), never, "{case}");
                shown += 1;
            } else {
                assert!(!once.contains("again"), "{case}");
                assert_eq!(once, never, "{case}");
            }
            // The message needs memory beside the page. It stays away, as before.
            assert!(!once.contains("message"), "{case}");
            assert!(!good.contains("again"), "{case}");
        }
    }
    assert!(shown > 100, "{shown}");
}

#[test]
fn owned_lists_detach_labels_validate_resources_and_replay_popups() {
    let mut original = [Draw::default(); 5];
    for (index, kind) in [
        Kind::Clear,
        Kind::TextHandle,
        Kind::Bitmap,
        Kind::Page,
        Kind::TextHandle,
    ]
    .into_iter()
    .enumerate()
    {
        original[index].kind = kind as u8;
        original[index].resource = (index * 10) as u32;
    }
    let mut labels = [String::from("header"), String::from("title")];
    let list = entry::List::capture(&original, 5, 19, |c| {
        Some(labels[(c.resource / 10 % 2) as usize].clone())
    })
    .unwrap();
    labels[1].clear();
    assert_eq!(list.receipt, 19);
    assert_eq!(list.leaves[0], "title");
    assert_eq!(
        list.commands.iter().map(|c| c.resource).collect::<Vec<_>>(),
        [0, 1, 2, 3, 4]
    );
    assert!(entry::List::capture(&original, 6, (), |_| Some(())).is_none());
    assert!(entry::List::capture(&original, 5, (), |c| (c.resource != 30).then_some(())).is_none());
    original[1].kind = Kind::HintText as u8;
    assert!(entry::List::capture(&original, 5, (), |_| Some(())).is_none());
    let mut out = [0; 3];
    assert!(entry::list_band(
        [1, 2, 3],
        &mut out,
        Some(&[5, 9, 1]),
        true,
        |p, bytes| {
            bytes[0] = bytes[0] * 2 + p;
            true
        }
    ));
    assert_eq!(out, [!51, !9, !1]);
    assert!(!entry::list_band(
        [1, 2, 3],
        &mut out,
        None,
        false,
        |p, _| {
            assert_ne!(p, 3);
            p != 2
        }
    ));
}

#[test]
fn epub_shared_reopen_or_first_paint_only() {
    struct Frozen;
    impl Drop for Frozen {
        fn drop(&mut self) {
            event("drop-page");
        }
    }
    impl entry::Page for Frozen {
        fn height(&self) -> usize {
            528
        }
        fn stride(&self) -> usize {
            99
        }
        fn paint(&self, b: &mut [u8], y: u16, n: u16) {
            assert_eq!(b.len(), 99 * usize::from(n));
            b.fill((y / 80) as u8);
        }
    }
    struct Saved(bool);
    impl entry::SavedPage for Saved {
        type Page = Frozen;
        fn reopen(&self) -> Option<Frozen> {
            event("reopen");
            self.0.then_some(()).map(|_| Frozen)
        }
    }
    for (repeat, shared, save, read, expected) in [
        (false, false, true, true, "drop-page "),
        (true, true, true, true, "drop-page "),
        (true, false, false, true, "save drop-page "),
        (true, false, true, false, "save drop-page reopen "),
        (true, false, true, true, "save drop-page reopen drop-page "),
    ] {
        let mut rows = entry::Epub::capture(Frozen, repeat, shared, || {
            event("save");
            save.then_some(Saved(read))
        })
        .unwrap();
        assert!(rows.band(480, 49).is_none());
        assert!(rows.band(-1, 1).is_none());
        assert!(rows.band(0, 81).is_none());
        assert_eq!(rows.band(480, 48).unwrap(), [6; 4752]);
        let mut next = Rows::Empty;
        rows.release_pixels_into(&mut next);
        rows.reset();
        let restored = next.prepare();
        assert_eq!(restored, repeat && (shared || save && read));
        if restored {
            assert_eq!(next.band(480, 48).unwrap(), [6; 4752]);
        }
        drop(next);
        assert_eq!(TRACE.take(), expected);
    }
}

#[test]
fn recording_restores_orientation_on_refusal() {
    use std::rc::Rc;
    struct Device(Rc<Cell<u8>>);
    impl entry::Recorder<Vec<u8>> for Device {
        type Pixels = Pixels;
        fn orientation(&self) -> u8 {
            self.0.get()
        }
        fn set_orientation(&self, o: u8) {
            self.0.set(o);
        }
        fn record(&mut self, saved: &mut Vec<u8>) -> Option<Pixels> {
            assert_eq!(self.orientation(), 3);
            saved.pop().map(|x| Pixels([x; 3]))
        }
        fn band(p: &mut Pixels, y: i32, n: i32) -> Option<&[u8]> {
            Saved::band(p, y, n)
        }
        fn release_underlay(&mut self, _: &mut Vec<u8>) {
            event("underlay");
        }
    }
    let orientation = Rc::new(Cell::new(3));
    let capture = entry::Recorded::capture(vec![9], Device(orientation.clone()));
    orientation.set(1);
    let mut rows = Rows::prepared(capture).unwrap();
    assert_eq!(rows.band(0, 3), Some([9u8; 3].as_slice()));
    assert_eq!(orientation.get(), 1);
    let mut next = Rows::Empty;
    rows.release_pixels_into(&mut next);
    assert!(!next.prepare());
    assert_eq!(orientation.get(), 1);
    assert_eq!(TRACE.take(), "release-pixels underlay ");
}
