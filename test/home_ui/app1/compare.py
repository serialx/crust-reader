"""Compare shipping bindings and original callbacks with the same recording HAL."""
from pathlib import Path
import random
import shutil
import subprocess
import sys
import tempfile

HERE = Path(__file__).resolve().parent
TEST = HERE.parents[1]
ROOT = TEST.parent
sys.path.insert(0, str(TEST / "reader_lifecycle"))
from test_popup_resource import native_leaf, definition
sys.path.insert(0, str(TEST))
from rust_host import rustc_cxx_link_args
sys.path.insert(0, str(TEST / "epub_legacy"))
import cache_path


def main(out):
    original = (HERE / "RustAppResources.cpp.txt").read_text()
    names = ("library_count", "library_row", "library_close", "book_open", "rounded_mask", "polygon_draw")
    leaves = "\n".join(f"auto {name} = {native_leaf(original, name)};" for name in names)
    native = (ROOT / "src/activities/RustAppResources.cpp").read_text()
    leaves += "\n" + cache_path.native_owner()
    for name in ("xtc", "is_open", "size", "seek", "read", "close"):
        signature = next(line.split("(")[0] + "(" for line in native.splitlines()
                         if line.startswith('extern "C"') and f" xp_home_{name}(" in line)
        leaves += "\n" + definition(native, signature)
    src = (HERE / "oracle.cpp").read_text().replace("// ORIGINALS", leaves)
    gfx = (ROOT / "lib/GfxRenderer/GfxRenderer.cpp").read_text()
    mask = definition(gfx, "void GfxRenderer::maskRoundedRectOutsideCorners(")
    src = src.replace("// MASK", mask.replace("GfxRenderer::", ""))
    fixture = (TEST / "section_golden/goldens/assembly-carry.txt").read_bytes()
    rng = random.Random(31)
    cases = []
    for paint in range(256):
        for fault in range(6):
            coords = [rng.randrange(-32768, 32768) for _ in range(4)]
            cases.append([*coords, paint, fault])
            cases.append([*fixture[paint:paint + 4], paint, fault])
    data = "".join(" ".join(map(str, row)) + "\n" for row in cases).encode()
    app = ROOT / "rust/crates/xp-ffi/src/app"
    cache_path.fixture(out)
    fixture_rs = out / "fixture.rs"
    fixture_rs.write_text(fixture_rs.read_text().replace("mod app {", "mod app { use crate::icons;"))
    shutil.copy(HERE / "probe.rs", out)
    platform = (app / "home_platform.rs").read_text()
    (out / "app/home_platform.rs").write_text(platform.replace("pub(super)", "pub(crate)").replace(
        "mod operations;", "pub(crate) mod operations;"))
    shutil.copytree(app / "home_platform", out / "app/home_platform")
    ops = out / "app/home_platform/operations.rs"
    ops.write_text(ops.read_text().replace("pub(super) fn ribbon", "pub(crate) fn ribbon"))
    rust = out / "probe"
    cpp = out / "oracle.cpp"
    obj = out / "platform.o"
    cpp.write_text(src)
    subprocess.run(["c++", "-std=c++20", "-DRUST_PROBE", "-c", cpp, "-o", obj], check=True)
    subprocess.run(["rustc", "--edition=2021", "-O", out / "probe.rs",
                    *rustc_cxx_link_args(obj), "-o", rust], check=True)
    actual = subprocess.check_output([rust], input=data)

    def compare(source):
        binary = out / "oracle"
        cpp.write_text(source)
        subprocess.run(["c++", "-std=c++20", cpp, "-o", binary], check=True)
        return subprocess.check_output([binary], input=data) == actual

    assert compare(src)
    faults = [("paint != 1", "paint == 1"), ("file.seekSet(offset)", "true"),
              ("file.isOpen()", "true"), ("!= static_cast<int>(length)", "< static_cast<int>(length) - 1"),
              ("case XP_APP_BOOK_XTC:", "case 3:"), ("if (rejection)", "if (!rejection)"),
              ("paint == 2", "paint == 3")]
    for before, after in faults:
        assert not compare(src.replace(before, after)), before
    print(f"{len(cases)} traces matched, {len(faults)} planted faults rejected")


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as directory:
        main(Path(directory))
