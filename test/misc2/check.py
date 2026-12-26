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


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as directory:
        modes(Path(directory))
