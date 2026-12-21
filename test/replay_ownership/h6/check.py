"""Drive H6 and the native list methods with H3's rows and H4's loan view."""
import os
from pathlib import Path
import runpy
import subprocess
import sys
from tempfile import TemporaryDirectory

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[2]
H3 = HERE.parent / "h3"
sys.path.insert(0, str(ROOT / "test/reader_lifecycle"))
from test_popup_resource import definition


def run(work, harness=HERE, source=ROOT / "src/components/ListBandPresentation.cpp"):
    native = source.read_text()
    names = ["uint32_t digest(", "struct ListBandPresentation::Frozen {",
             "size_t ListBandPresentation::planBytes(", "bool ListBandPresentation::releaseDetachedRows(",
             "bool ListBandPresentation::paintRows(", "uint32_t ListBandPresentation::feed(",
             "bool ListBandPresentation::operationSignature(", "bool ListBandPresentation::checkPixels("]
    (work / "methods.inc").write_text("\n".join(
        definition(native, name) + (";" if name.startswith("struct") else "") for name in names))
    cxx = os.environ.get("CXX", "c++")
    obj = work / "reference.o"
    subprocess.run([cxx, "-std=c++20", "-DFREEINK_DEVICE_X3=1", "-I", ROOT / "lib/GfxRenderer",
                    "-I", ROOT / "rust/crates/xp-ffi/include", "-I", work, "-c", harness / "Reference.cpp",
                    "-o", obj], check=True)

    # Compile the fixtures unchanged in a single crate so tests can borrow private Rows.
    features = runpy.run_path(str(H3 / "check.py"))["FEATURES"]
    flags = [arg for feature in features for arg in ("--cfg", f'feature="{feature}"')]
    rustc = ["rustc", "--edition=2021"]
    lib = work / "libxp_display.rlib"
    subprocess.run([*rustc, "--crate-name=xp_display", "--crate-type=rlib", *flags,
                    "crates/xp-display/src/lib.rs", "-o", lib], cwd=ROOT / "rust", check=True)
    (work / "x4.rs").write_bytes((H3 / "x4.rs").read_bytes())
    (work / "wire.rs").write_text((H3 / "wire.rs").read_text() +
                                  f'\n#[path = "{harness / "tests.rs"}"] mod tests;\n')
    exe = work / "test"
    subprocess.run([*rustc, "--test", "--cfg", "x3", work / "wire.rs", "--extern", f"xp_display={lib}",
                    "-C", f"link-arg={obj}", "-C", "link-arg=-lc++" if sys.platform == "darwin" else "link-arg=-lstdc++",
                    "-o", exe], cwd=ROOT / "rust", check=True)
    subprocess.run([exe, "--test-threads=1"], check=True, timeout=30)


if __name__ == "__main__":
    with TemporaryDirectory() as tmp:
        run(Path(tmp))
