"""Link the real by-value leaf to a changing pair of SDK slots and its Rust caller."""
from pathlib import Path
import os
import subprocess
import tempfile

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[1]


def main():
    # Catalog publishes once for the layout and again after the optical
    # measurement. The search button must consume the second publication.
    paint = (ROOT / "rust/crates/xp-ffi/src/app/catalog/shell/paint.rs").read_text()
    steps = ["network_layout::controls(&mut layout, body)", "optical_drop(layout.title_font)",
             "let tokens = crate::app::theme_tokens::refresh(body)", "tokens.min_touch_size",
             "(PHYSICAL.header_offset)()"]
    assert all(paint.count(step) == 1 for step in steps)
    positions = [paint.index(step) for step in steps]
    assert positions == sorted(positions)
    with tempfile.TemporaryDirectory() as tmp:
        work = Path(tmp)
        # Only the publication is simulated. Compile the same C++ return expression,
        # C header and Rust declaration as the device, including the ABI padding.
        source = (ROOT / "src/components/UIThemeTokens.cpp").read_text()
        (work / "UiAppHelpers.h").write_text((HERE / "TokenSlots.h").read_text())
        for stale in (False, True):
            cpp = work / "leaf.cpp"
            cpp.write_text(source.replace("t.spaceMd", "int16_t{8}") if stale else source)
            obj = work / "leaf.o"
            subprocess.run([os.environ.get("CXX", "c++"), "-std=c++17", "-I", ROOT / "rust/crates/xp-ffi/include",
                            "-c", cpp, "-o", obj], check=True)
            exe = work / "tokens"
            subprocess.run(["rustc", "--edition=2021", HERE / "theme_tokens.rs", "-C", f"link-arg={obj}",
                            "-o", exe], check=True)
            result = subprocess.run([exe], capture_output=True, text=True)
            if stale:
                assert result.returncode and "publication 3" in result.stderr, result.stderr
            else:
                result.check_returncode()
        print("Two cycles of thirteen independent changes matched. Rejected stale spaceMd.")


if __name__ == "__main__":
    main()
