"""Run the Details picture on the shown-list adapter and on the real cover surface."""
import os
from pathlib import Path
import subprocess
import sys
from tempfile import TemporaryDirectory

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[2]
sys.path.insert(0, str(ROOT / "test"))
from rust_host import cxx_command, rustc_cxx_link_args  # noqa: E402

APP = ROOT / "rust/crates/xp-ffi/src/app"


def build(work):
    for folder in ("app/scene", "app/page"):  # The #[path] of a nested module starts there.
        (work / folder).mkdir(parents=True)
    replay = (APP / "catalog/details/page/replay.rs").read_text().replace("pub(super)", "pub(crate)")
    (work / "replay.rs").write_text(replay)
    for name, source in (("shown_list.rs", APP / "scene/shown_list.rs"), ("list.rs", HERE.parent / "shown_list_frame.rs"),
                         ("scene.rs", ROOT / "rust/crates/xp-ui/src/scene.rs"), ("probe.rs", HERE / "probe.rs")):
        (work / name).write_text(source.read_text())
    native = (ROOT / "src/activities/util/DetailsSurface.cpp").read_text()
    (work / "surface.inc").write_text(native[native.index("extern GfxRenderer renderer;"):])
    surface = work / "surface.o"
    subprocess.run([
        *cxx_command(), "-std=c++20", "-DFREEINK_BAND_ONLY=1", "-DFREEINK_DRIVER_UC8253_X3=1",
        "-DCONFIG_IDF_TARGET_ESP32C3=1", "-I", ROOT / "rust/crates/xp-ffi/include",
        "-I", ROOT / "freeink-sdk/libs/ui/FreeInkUI/include", "-I", ROOT / "src/activities/util", "-I", work,
        "-c", HERE / "Details.cpp", "-o", surface], check=True)
    probe = work / "probe"
    subprocess.run([os.environ.get("RUSTC", "rustc"), "--edition=2021", work / "probe.rs", "-o", probe,
                    *rustc_cxx_link_args(surface)], check=True, cwd=ROOT / "rust")
    subprocess.run([probe], check=True, timeout=10)


if __name__ == "__main__":
    with TemporaryDirectory() as directory:
        build(Path(directory))
