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
    body = original[original.index("namespace {"):original.index("void NetworkModeSelectionActivity::physicalLayout")]
    header = (HERE / "legacy/NetworkModeSelectionActivity.h").read_text()
    cpp = """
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
enum class StrId { """ + ",".join(ids) + " };\n" + header[header.index("enum class"):] + body + """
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
    rust = "extern crate self as xp_core; pub mod i18n { pub mod ids {" + "".join(
        f"pub const {key}: u16 = {i};" for i, key in enumerate(ids)
    ) + """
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
            actual = run(work, "modes.rs", rust.replace("@ROWS@", str(path)),
                         ['--cfg=feature="usb-msc"'] if usb else [])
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
    cpp = """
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
""" + original[original.index("void startupLayout"):original.index("}  // namespace")] + """
""" + sampler[sampler.index("struct BootMetrics"):sampler.index('extern "C" const char* xp_boot_panic')] + """
extern "C" void set(int w, int h, int i) {
  renderer = {w, h};
  UITheme::getInstance() = {i, 4+i, 36-i, 2*i};
}
extern "C" void oldLayout(XpUiBootLayout* result) { startupLayout(result); }
"""
    path = work / "startup.cpp"
    path.write_text(cpp)
    obj = work / "startup.o"
    subprocess.run(["c++", "-std=c++20", "-I", ROOT / "lib/EpdFont", "-I",
                    ROOT / "rust/crates/xp-ffi/include", "-c", path, "-o", obj], check=True)
    layout = (ROOT / "rust/crates/xp-ui/src/boot/view.rs").read_text()
    probe = """
extern crate self as xp_ui;
pub mod scene {
    #[repr(C)]
    #[derive(Default, Debug, Clone, Copy, PartialEq)]
    pub struct Rect { pub x:i16, pub y:i16, pub w:i16, pub h:i16 }
}
mod view {
    use super::scene::Rect;
    #[derive(Debug, PartialEq)]
""" + layout[layout.index("#[repr(C)]"):layout.index("pub const LOGO")] + """
}
""" + rust[rust.index("#[repr(C)]"):rust.index("unsafe extern")] + """
unsafe extern "C" {
    safe fn xp_boot_metrics() -> BootMetrics;
    safe fn set(w: i32, h: i32, i: i32);
    safe fn oldLayout(out: &mut view::Layout);
}
""" + rust[rust.index("fn screen_layout"):rust.index("#[cfg(any(")] + """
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
    for fault in (False, True):
        source = probe.replace("m.header", "m.top") if fault else probe
        difference = run(work, "boot.rs", source, ["-C", f"link-arg={obj}"])
        assert bool(difference) == fault
    print("Boot layout agrees across orientations and 32 metric sets. Rejected a swapped header.")


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as directory:
        modes(Path(directory))
        startup(Path(directory))
