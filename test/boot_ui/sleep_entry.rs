//! Compare resource order with the native implementation while it still ships.
use std::{
    cell::{Cell, RefCell},
    ffi::CStr,
    fs,
    path::PathBuf,
    process::{Command, Stdio},
};
use xp_ui::boot::{sleep_plan, SleepPlan, SleepRoute};

#[path = "../../rust/crates/xp-ui/src/boot/sleep_files.rs"]
mod files;
#[path = "../../rust/crates/xp-ui/src/boot/sleep.rs"]
mod sleep;
use sleep::{Cover, Host, Inputs, Rows};

thread_local! {
    static TRACE: RefCell<String> = const { RefCell::new(String::new()) };
}
fn event(name: &str) {
    TRACE.with_borrow_mut(|trace| {
        trace.push_str(name);
        trace.push(' ');
    });
}

#[derive(Default)]
struct Page {
    live: bool,
    failed: bool,
    fixed: bool,
}
impl Rows for Page {
    fn prepare(&mut self) -> bool {
        if self.live {
            event("prepare");
            if self.failed {
                self.reset();
            }
        }
        self.live
    }
    fn reset(&mut self) {
        if self.live {
            event("release");
            self.live = false;
        }
    }
    fn release_pixels_into(&mut self, background: &mut Self) {
        if self.live && !self.fixed {
            event("release-pixels");
            std::mem::swap(self, background);
        }
    }
}
impl Drop for Page {
    fn drop(&mut self) {
        self.reset();
    }
}

struct Guard;
impl Drop for Guard {
    fn drop(&mut self) {
        event("unlock");
    }
}
#[derive(Default)]
struct Standby(bool);
impl Drop for Standby {
    fn drop(&mut self) {
        if self.0 {
            event("discard");
        }
    }
}

struct Fake<'a> {
    flags: &'a str,
    inputs: Inputs,
    entering: bool,
    published: Cell<bool>,
}
impl Fake<'_> {
    fn has(&self, name: &str) -> bool {
        self.flags.split(',').any(|s| s == name)
    }
}
struct Frame<'a>(&'a Fake<'a>);
impl sleep::Moon for Frame<'_> {
    fn save(&mut self) -> bool {
        event("open");
        if self.0.has("open") {
            return false;
        }
        event("full");
        let complete = !self.0.has("short") && !self.0.has("band");
        if complete {
            event("tail");
        }
        event("close");
        complete && !self.0.has("close")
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
    type Rows = Page;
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
    fn capture(&self, rows: &mut Page, quick: bool, repeat: bool) -> bool {
        if self.has("missing") {
            return false;
        }
        event(if quick {
            "quick"
        } else if repeat {
            "repeat"
        } else {
            "once"
        });
        rows.live = !(self.has("capture") || self.entering && self.has("recapture"));
        rows.fixed = self.has("fixed");
        rows.failed = self.has("prepare");
        rows.live
    }
    fn publish(&self, rows: &Page) {
        assert!(rows.live);
        self.published.set(true);
        event("publish");
    }
    fn end_reader_page(&self) {
        event("end-page");
    }
    fn try_lock(&self) -> Option<Guard> {
        event("try");
        (!self.has("busy")).then(|| Guard)
    }
    fn still_displayed(&self, _: &Page) -> bool {
        self.published.get() && !self.has("replace") && !self.has("replay")
    }
    fn unpublish(&self, _: &Page) {
        self.published.set(false);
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
        event(if dark { "dark" } else { "light" });
        standby.0 = !self.has("reserve");
        standby.0
    }
    fn show_reserved(&self, standby: &mut Standby) {
        assert!(standby.0);
        standby.0 = false;
        event("install");
        event("clean");
    }
    fn message(&self, rows: &Page, invert: bool) {
        event(if rows.live { "page" } else { "white" });
        event(if invert { "inverse-message" } else { "message" });
    }
    fn buffered_popup(&self, preserve: bool) {
        event(if preserve { "preserve" } else { "popup" });
    }
    fn release_fonts(&self) {
        event("fonts");
    }
    fn moon<'a>(&'a self, rows: &'a Page) -> Option<Frame<'a>> {
        assert!(rows.live);
        event("moon");
        (!self.has("moon")).then(|| Frame(self))
    }
    fn frame_exists(&self) -> bool {
        event("exists");
        self.has("stale")
    }
    fn remove_frame(&self) {
        event("remove");
    }
    fn buffered_moon(&self) {
        event("moon");
        if !self.has("moon") {
            event(if self.has("x3") { "gray" } else { "fast" });
        }
    }
    fn blank(&self) -> bool {
        event(if self.banded() { "half-blank" } else { "blank" });
        if self.has("blank") {
            return false;
        }
        if !self.banded() {
            event("clean");
        }
        true
    }
    fn buffered_default(&self, dark: bool) {
        event("default");
        if !self.has("default") {
            if dark {
                event("invert");
            }
            event("clean");
        }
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
    fn overlay(&self, background: Option<&mut Page>, invert: bool) -> bool {
        assert_eq!(invert, self.inputs.inverted);
        event(if background.is_some_and(|p| p.live) {
            "overlay-page"
        } else {
            "overlay"
        });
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
    let source =
        fs::read_to_string(root.join("src/activities/boot_sleep/SleepActivity.cpp")).unwrap();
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
    let boot =
        fs::read_to_string(root.join("src/activities/boot_sleep/BootUiActivity.cpp")).unwrap();
    let moon = &boot[boot.find("bool BootUiActivity::presentMoonScene(").unwrap()..];
    fs::write(
        dir.0.join("save.inc"),
        &moon[moon.find("HalFile file;").unwrap()..moon.find("\n}").unwrap()],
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
        published: Cell::new(false),
    };
    {
        let mut previous = Page::default();
        if !host.has("bootstrap") {
            sleep::freeze(&host, &mut previous);
        }
        event("enter");
        host.entering = true;
        host.inputs = after;
        sleep::enter(&host, &mut previous);
    }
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
        "reserve",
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
        "buffered,usb,x3",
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
                    for fault in faults {
                        let flags = format!(",{fault},{},", if reader { "reader" } else { "home" });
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
        assert_eq!(actual, reference, "{case}");
    }
    println!("{} paired sleep traces", traces.len());
}
