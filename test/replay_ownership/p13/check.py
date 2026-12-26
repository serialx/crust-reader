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


FROZEN = ROOT / "test/home1/frozen"


def build(work, old=False, fault=False):
    for folder in ("app/scene", "app/page"):  # The #[path] of a nested module starts there.
        (work / folder).mkdir(parents=True)
    path = FROZEN / "replay.rs.txt" if old else APP / "catalog/details/page/replay.rs"
    replay = path.read_text().replace("pub(super)", "pub(crate)")
    if not old:
        cover = (APP / "catalog/details/page/cover.rs").read_text()
        cover = cover.replace("pub(in super::super) fn detach", "pub(crate) fn detach")
        if fault == "placeholder":
            draw = "placeholder_on(c.rect, plan.cast())"
            assert replay.count(draw) == 1
            replay = replay.replace(draw, "placeholder_on(Rect::default(), plan.cast())")
        if fault == "crop":
            assert cover.count("left * 8") == 1
            cover = cover.replace("left * 8", "left * 8 + 1")
        (work / "cover.rs").write_text(cover)
        (work / "card.rs").write_text((APP.parent / "library/card.rs").read_text())
    (work / "replay.rs").write_text(replay)
    for name, source in (("shown_list.rs", APP / "scene/shown_list.rs"), ("list.rs", HERE.parent / "shown_list_frame.rs"),
                         ("scene.rs", ROOT / "rust/crates/xp-ui/src/scene.rs"), ("probe.rs", HERE / "probe.rs")):
        (work / name).write_text(source.read_text())
    path = FROZEN / "DetailsSurface.cpp" if old else ROOT / "src/activities/util/DetailsRaster.cpp"
    native = path.read_text()
    probe = (work / "probe.rs").read_text().replace('LOG.with(|log| log.borrow_mut().push(text));',
            'println!("{text}"); LOG.with(|log| log.borrow_mut().push(text));')
    if not old:
        probe = probe.replace("pub mod page {", "pub mod page { pub struct Surface(pub *mut c_void);")
        probe += '\nmod library { pub mod builder { pub enum Stats {} } #[path = "../card.rs"] pub mod card; }\n'
        (work / "library").mkdir()
        probe = probe.replace('fn xp_native_details_drop(surface: Raw);','fn xp_native_details_drop(surface: Raw, taken:bool);')
        probe = probe.replace('xp_native_details_drop(self.surface);',
                'xp_native_details_drop(self.surface, app::page::replay::detach(&app::page::Surface(self.surface)));')
    (work / "probe.rs").write_text(probe)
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
    result = subprocess.run([probe], capture_output=True, timeout=10)
    if fault:
        assert result.returncode and b"assertion" in result.stderr, f"missed displaced {fault}"
        return
    if result.returncode:
        raise RuntimeError(result.stderr.decode())
    return result.stdout


if __name__ == "__main__":
    with TemporaryDirectory() as directory:
        root = Path(directory)
        reference = build(root / "original", old=True)
        assert build(root / "rust") == reference
        for fault in ("crop", "placeholder"):
            build(root / fault, fault=fault)
        print(f"Details matched {len(reference)} trace bytes and rejected a displaced crop and a displaced placeholder")
