"""Compile the fd624d61d screen code next to its Rust replacement."""

from pathlib import Path
import subprocess
import tempfile

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[1]
APP = ROOT / "rust/crates/xp-ffi/src/app"


def run(work, name, source, flags=()):
    rust = name.endswith(".rs")
    path = work / name
    path.write_text(source)
    exe = path.with_suffix("")
    compiler = ["rustc", "--edition=2021"] if rust else ["c++", "-std=c++20"]
    subprocess.run([*compiler, *flags, path, "-o", exe], cwd=ROOT / "rust", check=True)
    return subprocess.check_output([exe])


def modes(work):
    keys = "JOIN_NETWORK JOIN_DESC CALIBRE_WIRELESS CALIBRE_DESC CREATE_HOTSPOT HOTSPOT_DESC OPDS_BROWSER OPDS_DESC USB_DRIVE USB_DRIVE_DESC".split()
    ids = [f"STR_{key}" for key in keys]
    original = (HERE / "legacy/NetworkModeSelectionActivity.cpp").read_text()
    body = original[
        original.index("namespace {") : original.index("void NetworkModeSelectionActivity::physicalLayout")
    ]
    header = (HERE / "legacy/NetworkModeSelectionActivity.h").read_text()
    cpp = (
        """
#include <cstdio>
#include <cstdint>
struct GfxRenderer {} display;
struct MappedInputManager {} input;
struct XpUiSettingsLayout {};
struct XpNetworkModeRows { const uint8_t* icons[5]; uint16_t keys[5][2], count; };
struct { bool pluginsEnabled; } SETTINGS;
struct { bool servers; bool hasServers() { return servers; } } OPDS_STORE;
enum class UIIcon { Wifi, Library, Hotspot, Usb, Book };
struct Bitmap { const uint8_t* data; };
Bitmap listIconFor(UIIcon id, int size) {
  static const uint8_t masks[] = {0,1,2,3,4};
  return {size == 32 ? masks + int(id) : nullptr};
}
enum class StrId { """
        + ",".join(ids)
        + " };\n"
        + header[header.index("enum class") :]
        + body
        + """
int main() {
  for (int n=0; n<4; ++n) {
    SETTINGS.pluginsEnabled = n & 1;
    OPDS_STORE.servers = n & 2;
    NetworkModeSelectionActivity menu(display, input);
    OPDS_STORE.servers = !OPDS_STORE.servers;
    auto rows = menu.visibleRows();
    for (int i=0; i<rows.count; ++i)
      printf("%u %u %u\\n", *rows.icons[i], rows.keys[i][0], rows.keys[i][1]);
    printf("count %u\\n", rows.count);
  }
}
"""
    )
    rust = (
        "extern crate self as xp_core; pub mod i18n { pub mod ids {"
        + "".join(f"pub const {key}: u16 = {i};" for i, key in enumerate(ids))
        + """
}}
mod app {
    #[path = "@ROWS@"]
    mod rows;
    pub fn show() {
        for n in 0..4 {
            let rows = rows::ModeRows::new(n & 1 != 0, n & 2 != 0);
            for i in 0..rows.count {
                let mode = rows.mode(i.into()).unwrap();
                let [label, desc] = mode.keys();
                println!("{} {label} {desc}", mode as u8);
            }
            assert!(rows.mode(rows.count.into()).is_none());
            println!("count {}", rows.count);
        }
    }
}
fn main() { app::show() }
"""
    )
    fixture = (ROOT / "test/ui_network/modes_geometry.golden").read_text()
    counts = {int(line.split()[4]) for line in fixture.splitlines() if line.startswith("modes ")}
    source = (APP / "network_modes/rows.rs").read_text()
    for usb in (0, 1):
        expected = run(work, "modes.cpp", cpp, [f"-DFREEINK_CAP_USB_MSC={usb}"])
        if not usb:
            assert counts == {int(s.split()[1]) for s in expected.splitlines() if s.startswith(b"count ")}
        for fault in (False, True):
            path = work / "rows.rs"
            path.write_text(source.replace("plugins || !servers", "plugins || servers") if fault else source)
            actual = run(
                work,
                "modes.rs",
                rust.replace("@ROWS@", str(path)),
                ['--cfg=feature="usb-msc"'] if usb else [],
            )
            assert (actual != expected) == fault
    print("Modes agree for both USB profiles. Rejected inverted OPDS visibility.")


def startup(work):
    original = (HERE / "legacy/StartupResources.cpp").read_text()
    sampler = (ROOT / "src/activities/boot_sleep/StartupResources.cpp").read_text()
    rust = (APP / "startup.rs").read_text()
    spec = (ROOT / "test/ui_network/modes_geometry.golden").read_text()
    sizes = set()
    for row in spec.splitlines():
        if row.startswith("modes "):
            _, panel, rotation, *_ = map(str, row.split())
            size = (528, 792) if int(panel) else (480, 800)
            sizes.add(size[::-1] if int(rotation) % 2 else size)
    cpp = (
        """
#include <cstdio>
#include <xp_ui_boot.h>
#include <BuiltinFontIds.h>
struct Renderer {
  int w, h;
  int getScreenWidth() { return w; }
  int getScreenHeight() { return h; }
} renderer;
struct UITheme {
  int contentSidePadding, topPadding, headerHeight, verticalSpacing;
  static UITheme& getInstance() { static UITheme t; return t; }
  const UITheme& getMetrics() { return *this; }
};
"""
        + original[original.index("void startupLayout") : original.index("}  // namespace")]
        + """
"""
        + sampler[sampler.index("struct BootMetrics") : sampler.index('extern "C" const char* xp_boot_panic')]
        + """
extern "C" void set(int w, int h, int i) {
  renderer = {w, h};
  UITheme::getInstance() = {i, 4+i, 36-i, 2*i};
}
extern "C" void oldLayout(XpUiBootLayout* result) { startupLayout(result); }
"""
    )
    path = work / "startup.cpp"
    path.write_text(cpp)
    obj = work / "startup.o"
    subprocess.run(
        [
            "c++",
            "-std=c++20",
            "-I",
            ROOT / "lib/EpdFont",
            "-I",
            ROOT / "rust/crates/xp-ffi/include",
            "-c",
            path,
            "-o",
            obj,
        ],
        check=True,
    )
    layout = (ROOT / "rust/crates/xp-ui/src/boot/view.rs").read_text()
    probe = (
        """
extern crate self as xp_ui;
pub mod scene {
    #[repr(C)]
    #[derive(Default, Debug, Clone, Copy, PartialEq)]
    pub struct Rect { pub x:i16, pub y:i16, pub w:i16, pub h:i16 }
}
mod view {
    use super::scene::Rect;
    #[derive(Debug, PartialEq)]
"""
        + layout[layout.index("#[repr(C)]") : layout.index("pub const LOGO")]
        + """
}
"""
        + rust[rust.index("#[repr(C)]") : rust.index("unsafe extern")]
        + """
unsafe extern "C" {
    safe fn xp_boot_metrics() -> BootMetrics;
    safe fn set(w: i32, h: i32, i: i32);
    safe fn oldLayout(out: &mut view::Layout);
}
"""
        + rust[rust.index("fn screen_layout") : rust.index("#[cfg(any(")]
        + """
fn main() {
    for (w,h) in SIZES {
        for i in 0..32 {
            set(w,h,i);
            let mut expected = view::Layout::default();
            oldLayout(&mut expected);
            if expected != screen_layout() { println!("different"); }
        }
    }
}
""".replace("SIZES", str(sorted(sizes)))
    )
    for fault in (False, True):
        source = probe.replace("m.header", "m.top") if fault else probe
        difference = run(work, "boot.rs", source, ["-C", f"link-arg={obj}"])
        assert bool(difference) == fault
    print("Boot layout agrees across orientations and 32 metric sets. Rejected a swapped header.")


def opds(work):
    old = (HERE / "legacy/OpdsBrowserNative.cpp").read_text()
    native = (ROOT / "src/activities/browser/OpdsBrowserNative.cpp").read_text()
    opened = native[
        native.index('extern "C" bool xp_opds_open') : native.index('extern "C" bool xp_opds_ensure')
    ]
    magic = old[
        old.index("[](const char* path, uint8_t* magic)") : old.index(",\n    library::dirtyServices")
    ]
    cpp = (
        """
#include <cstdint>
#include <cstdio>
#include <cstring>
#include <new>
#include <cassert>
static uint32_t sample, trace;
static int count, result;
struct HalFile {
  bool opened = false;
  HalFile() { trace = trace * 10 + 1; }
  void read(uint8_t* out, size_t n) {
    assert(n == 4);
    trace = trace * 10 + 3;
    memcpy(out, &sample, count);
  }
  bool isOpen() { trace = trace * 10 + 4; return opened; }
  void close() { trace = trace * 10 + 5; opened = false; }
  ~HalFile() { assert(!opened); trace = trace * 10 + 6; }
};
struct {
  bool openFileForRead(const char* tag, const char* path, HalFile& file) {
    assert(!strcmp(tag, "OPDS") && !strcmp(path, "/book.epub"));
    trace = trace * 10 + 2;
    file.opened = result != 0;
    return result == 1;
  }
} Storage;
"""
        + opened
        + """
extern "C" void xp_native_sd_handle_init(void* s) { new (s) HalFile; }
extern "C" void xp_native_sd_handle_destroy(HalFile* s) { s->~HalFile(); }
extern "C" bool xp_web_sd_opened(HalFile* s) { return s->isOpen(); }
extern "C" void xp_native_sd_file_close(HalFile* s) { s->close(); }
extern "C" int32_t xp_native_sd_file_read(HalFile* s, uint8_t* b, size_t n) { s->read(b,n); return count; }
extern "C" uint32_t events() { const auto t = trace; trace = 0; return t; }
extern "C" const uint8_t* xp_opds_library(void* storage, uint8_t** flag) {
  static uint8_t dirty;
  static void* live;
  if (flag) {
    assert(!live);
    live = storage;
    dirty = 0;
    *flag = &dirty;
    *static_cast<uint8_t*>(storage) = 42;
    trace = trace * 10 + 7;
    return static_cast<uint8_t*>(storage);
  }
  assert(live == storage && dirty == 1);
  live = nullptr;
  trace = trace * 10 + 8;
  return nullptr;
}
extern "C" void xp_opds_downloading(const char* url, const char* path) {
  assert(!strcmp(url, "fixture") && !strcmp(path, "/book.epub"));
  trace = trace * 10 + 1;
}
extern "C" void xp_opds_mkdir_failed(const char* name) {
  assert(!strcmp(name, "/books"));
  trace = trace * 10 + 2;
}
extern "C" void xp_opds_move_failed(const char* name) {
  assert(!name);
  trace = trace * 10 + 3;
}
extern "C" uint32_t reference(uint32_t bytes, int n, int status) {
  sample = bytes;
  result = status;
  count = n;
  uint32_t out = 0;
  auto check = """
        + magic
        + """;
  check("/book.epub", reinterpret_cast<uint8_t*>(&out));
  return out;
}
"""
    )
    path = work / "opds.cpp"
    path.write_text(cpp)
    obj = work / "opds.o"
    subprocess.run(["c++", "-std=c++20", "-fno-exceptions", "-c", path, "-o", obj], check=True)
    rust = """
#![allow(dead_code)]
extern crate self as xp_core;
pub mod sdfont { pub mod io { pub type Slot = [usize;4]; } }
mod font_sd {
    use crate::sdfont::io::Slot;
    extern "C" {
        pub fn xp_native_sd_handle_init(s: *mut Slot);
        pub fn xp_native_sd_handle_destroy(s: *mut Slot);
        pub fn xp_native_sd_file_close(s: *mut Slot);
        pub fn xp_native_sd_file_read(s: *mut Slot, b: *mut u8, n: usize) -> i32;
    }
}
mod hal { #[path = "@SD@"] pub mod sd; }
mod library { pub mod builder {
    pub type LibraryIo = u8;
    pub fn dirty(io: &u8, flag: &mut u8, op: u8) {
        assert_eq!((*io, *flag, op), (42, 0, 1));
        *flag = 1;
    }
} }
struct Text(&'static core::ffi::CStr);
impl Text {
    fn bytes(&self) -> &[u8] { self.0.to_bytes() }
    fn is_empty(&self) -> bool { self.bytes().is_empty() }
}
use core::{ffi::c_char, ptr};
@C_POINTER@
fn file_name(text: &Text) -> &core::ffi::CStr { text.0 }
#[path = "@NATIVE@"] mod native;
#[path = "@STORAGE@"] mod storage;
unsafe extern "C" {
    safe fn reference(b: u32, n: i32, status: i32) -> u32;
    safe fn events() -> u32;
}
fn main() {
    hal::sd::mark_library_dirty();
    assert_eq!(events(), 78);
    native::downloading(&Text(c"fixture"), &Text(c"/book.epub"));
    native::mkdir_failed(c"/books");
    native::move_failed(&Text(c""));
    assert_eq!(events(), 123);
    let mut sample = u32::from_ne_bytes(*b"@MAGIC@");
    for _ in 0..128 {
        for count in 0..=4 {
            for status in 0..3 {
                let expected = reference(sample, count, status);
                let calls = events();
                let got = storage::magic(c"/book.epub");
                if u32::from_ne_bytes(got) != expected || events() != calls {
                    println!("different");
                    return;
                }
            }
        }
        sample = sample.wrapping_mul(1664525).wrapping_add(1013904223);
    }
}
"""
    fixture = (ROOT / "test/epubs/test_hidden.epub").read_bytes()[:4]
    rust = rust.replace("@MAGIC@", "".join(f"\\x{b:02x}" for b in fixture))
    browser = (APP / "catalog/opds.rs").read_text()
    rust = rust.replace("@C_POINTER@", browser[browser.index("fn c(text:") : browser.index("/// tr(id)")])
    rust = rust.replace("@NATIVE@", str(APP / "catalog/opds/native.rs"))
    source = (APP / "catalog/opds/storage.rs").read_text()
    storage = work / "storage.rs"
    rust = rust.replace("@SD@", str(APP.parent / "hal/sd.rs")).replace("@STORAGE@", str(storage))
    for fault in (False, True):
        storage.write_text(
            source.replace("let mut bytes = [0; 4]", "let mut bytes = [1; 4]") if fault else source
        )
        diff = run(work, "opds.rs", rust, ["-C", f"link-arg={obj}"])
        assert bool(diff) == fault
    print("OPDS marker lifetime and borrowed log arguments agree.")
    print("OPDS bytes and file lifetime agree for 1,920 reads. Rejected a wrong short-read tail.")


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as directory:
        modes(Path(directory))
        startup(Path(directory))
        opds(Path(directory))
