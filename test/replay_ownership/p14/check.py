"""Exercise the stored Home callback with native recording and real repeat capture."""
import os
from pathlib import Path
import subprocess
import sys
from tempfile import TemporaryDirectory

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[2]
sys.path.insert(0, str(HERE.parent))
from p03.check import H9, definition, fixture, replace_once


def build(work):
    fake = replace_once(fixture(work), "bool install() { return true; }", """
        bool install() { return scenario != "install"; }
        void publishRecord() { renderer.current = &history->source; }
        uint32_t homePlanSignature() const { return scenario == "digest" ? 42 : 41; }
        void homeWindow(void*) {}
        XpUiPlan* recordingList() { return nullptr; }
        """)
    fake = replace_once(fake, "int angle = 1;", """
        int angle = 1;
        int getScreenWidth() { return 32; }
        int getScreenHeight() { return 24; }
        """)
    (work / "fixture.inc").write_text(fake)
    chrome = (ROOT / "src/components/ListBandChrome.cpp").read_text()
    (work / "home.inc").write_text("\n".join([
        chrome[chrome.index("bool recordHomeArt("):chrome.index("}  // namespace")],
        *(definition(chrome, 'extern "C" ' + name + '(') for name in (
            "const void* xp_native_home_current", "void* xp_native_home_band_prepare",
            "bool xp_native_home_band_replay", "void xp_native_home_band_release",
            "void xp_native_home_restore_cover_underlay", "void xp_native_home_band_forget"))]))
    rust = ROOT / "rust/crates"
    bands = (rust / "xp-ffi/src/app/home/bands.rs").read_text()
    # H9 has a shorter status sample and 64-bit pointers. Check its prefix in Home.cpp.
    bands = bands[bands.index("type Raw"):bands.index("pub(super) struct Metrics")] + \
        bands[bands.index("struct Bindings"):bands.index("fn ribbon_spans")]
    bands = replace_once(bands, "MaybeUninit<u32>; 13", "MaybeUninit<u64>; 9")
    bands = replace_once(bands, "[Command; 2]", "[u64; 10]")
    bands = replace_once(bands, "align_of::<Command>()", "align_of::<u64>()")
    (work / "bands.rs").write_text(bands)
    (work / "scene.rs").write_text((rust / "xp-ui/src/scene.rs").read_text())
    (work / "probe.rs").write_text((HERE / "probe.rs").read_text())
    lib = work / "probe.a"
    subprocess.run(["rustc", "--edition=2021", "--crate-type=staticlib", "-Cpanic=abort",
                    work / "probe.rs", "-o", lib], check=True, cwd=ROOT / "rust")
    exe = work / "probe"
    subprocess.run([os.environ.get("CXX", "c++"), "-std=c++20", "-DFREEINK_DEVICE_X3=1",
                    "-I", ROOT / "lib/GfxRenderer", "-I", ROOT / "rust/crates/xp-ffi/include",
                    "-I", ROOT / "freeink-sdk/libs/ui/FreeInkUI/include", "-I", work, "-I", H9,
                    HERE / "Home.cpp", lib, "-o", exe], check=True)
    subprocess.run([exe], check=True, timeout=10)


if __name__ == "__main__":
    with TemporaryDirectory() as directory:
        build(Path(directory))
