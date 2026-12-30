"""Keep and release a shown screen that C++ or Rust owns, below the shipping popup.

The renderer's record, the kept lists, the popup and the Rust owner are the shipping text. The band
painter is a stand-in: a screen paints its number, and a popup adds its message count.
With --faults, also check that seeded defects in the shipping text fail.
"""
from concurrent.futures import ThreadPoolExecutor
import os
from pathlib import Path
import subprocess
import sys
from tempfile import TemporaryDirectory

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[2]
sys.path.insert(0, str(ROOT / "test/reader_lifecycle"))
from test_popup_resource import definition, replace_once  # noqa: E402
sys.path.insert(0, str(HERE.parent / "popup"))
from library import OVERLAY, library  # noqa: E402

SOURCE = ROOT / "lib/GfxRenderer/PresentationSource.h"
RENDERER = ROOT / "lib/GfxRenderer/GfxRenderer.h"
# The last native list stands for a screen that C++ owns.
LIST = HERE.parent / "reference/recorder/components"
POPUP = ROOT / "src/components/PopupPresentation.cpp"
READER = ROOT / "src/activities/reader/RustEpubResources.cpp"
KEPT = ROOT / "rust/crates/xp-ffi/src/app/scene/kept.rs"
FAULTS = (
    ("a stale owner withdraws its successor", RENDERER,
     "if (presentationSource() == source) publishPresentation(nullptr);", "publishPresentation(nullptr);"),
    ("a wrong owner releases the kept screen", RENDERER,
     "if (!screen || navigationOrigin_ != screen) return false;", "if (!navigationOrigin_) return false;"),
    ("a release is not reported", RENDERER, "->release();\n    return true;\n", "->release();\n    return false;\n"),
    ("a released screen stays kept", RENDERER, "std::exchange(navigationOrigin_, nullptr)->release();",
     "navigationOrigin_->release();"),
    ("a release leaks the reference", RENDERER, "std::exchange(navigationOrigin_, nullptr)->release();",
     "navigationOrigin_ = nullptr;"),
    ("a kept screen survives the next list", RENDERER, "      navigationOrigin_->release();\n      navigationOrigin_ = nullptr;\n", ""),
    ("the old kept screen leaks", RENDERER, "if (navigationOrigin_) navigationOrigin_->release();", ""),
    ("a popup stays over the old screen", RENDERER, "current->replaceUnderlay(next);", "(void)current;"),
    ("a popup does not hold the kept screen", SOURCE, "    if (next) next->retain();\n    if (pinned)", "    if (pinned)"),
    ("a closed popup leaks the kept screen", KEPT, "            unsafe { release_reference(self.pinned) }\n", ""),
    ("a Rust popup does not hold the kept screen", KEPT, "        add(ptr::addr_of!((*next).references), 1);\n", ""),
    ("a visit does not hold the screen", SOURCE, "    self->retain();\n    const bool ok = self->operations->rows(self, use, context, detached, repeat);\n    self->release();",
     "    const bool ok = self->operations->rows(self, use, context, detached, repeat);"),
    ("only a popup is recognised", SOURCE, "source && source->replay == visit ?",
     "source && source->replay == visit && static_cast<OwnedPresentation*>(source->owner)->isOverlay() ?"),
    ("a kept list is taken for a popup", KEPT, "filter(|&head| !ptr::eq((*head).underlying, head.cast()))", "filter(|_| true)"),
    ("a popup hides the screen below it", KEPT, "from(source).map_or(source, |head| (*head).underlying)", "source"),
    ("a wider label below stays covered", OVERLAY, " || b[2] > new[2]", ""),
    ("a popup keeps no owner below", OVERLAY, "    layer.replace_root(root);\n", "    let _ = root;\n"),
    ("a refused popup is not tried again", OVERLAY, "if snap.is_none() && outgoing {", "if false {"),
    ("a cleared screen stays below the next popup", OVERLAY, "white: old.is_some_and(|o| o.clear || o.white)", "white: false"),
    ("Rust has another mark", KEPT, "replay: xp_native_screen_mark(),", "replay: {\n                        unsafe extern \"C\" fn other(_: Raw, _: Use, _: Raw, _: Raw, _: bool) -> bool {\n"
     "                            false\n                        }\n                        other\n                    },"),
    ("Rust drops the kept reference", KEPT, "        core::mem::forget(screen);\n", ""),
    ("a Rust copy has no reference", KEPT, "        unsafe { add(ptr::addr_of!((*self.0.as_ptr()).head.references), 1) };\n", ""),
    ("a Rust handle leaks its reference", KEPT, "        unsafe { release_reference(self.0.as_ptr().cast()) }", ""),
    ("a Rust screen is a layer", KEPT, "underlying: owner.cast(),", "underlying: ptr::null(),"),
    ("a refused Rust screen takes the operands", KEPT, "        let screen = head(",
     "        let taken = value();\n        let value = move || taken;\n        let screen = head("),
)


def reader(fault):
    """Read a shipping file, with the seeded defect if it belongs there."""
    def source(path):
        text = path.read_text()
        return replace_once(text, *fault[1:]) if fault and fault[0] == path else text
    return source


def shipping(work, source):
    """Cut the record, the redraw below a popup and the kept owner out of the shipping files."""
    renderer, popup = source(RENDERER), source(POPUP)
    header, kept_list = ((LIST / f"NavigationList.{kind}").read_text() for kind in ("h", "cpp"))
    (work / "PresentationSource.h").write_text(source(SOURCE))
    start = renderer.index("  const PresentationSource* presentationSource() const {")
    (work / "publication.inc").write_text(renderer[start:renderer.index("#endif", start)])
    (work / "list.inc").write_text(
        header[header.index("class NavigationList :"):header.rindex("#endif")] +
        kept_list[kept_list.index("NavigationList::NavigationList("):kept_list.rindex("#endif")])
    (work / "popup.inc").write_text(popup[popup.index("extern \"C\" bool xp_screen_redraw("):popup.rindex("#endif")])
    (work / "leaves.inc").write_text(definition(source(READER), 'extern "C" void xp_native_source_publish('))
    (work / "kept.rs").write_text(source(KEPT))
    listing = (ROOT / "rust/crates/xp-ffi/src/app/presentation_source.rs")
    if not listing.exists():
        listing = ROOT / "rust/crates/xp-ffi/src/app/scene/list.rs"
    types = listing.read_text()
    (work / "types.rs").write_text("\n".join(
        next(line for line in types.splitlines() if line.startswith(f"pub(in crate::app) type {name} "))
        for name in ("Use", "Replay")))


def link_native(work, fault, main, flags, archive, exe):
    # The positive build finishes before main() starts any fault. A Rust
    # change leaves its C++ counterpart intact. Check all generated native
    # includes before sharing that object, and compile every C++ fault.
    compiler = os.environ.get("CXX", "c++")
    if fault and fault[0].suffix == ".rs":
        for path in work.rglob("*"):
            if path.is_file() and path.suffix in (".inc", ".h", ".cpp"):
                assert path.read_bytes() == (work.parent / path.relative_to(work)).read_bytes(), path
        obj = work.parent / "native.o"
    else:
        obj = work / "native.o"
        subprocess.run([sys.executable, ROOT / "test/host_cxx.py", compiler, *flags,
                        "-pthread", "-c", main, "-o", obj], cwd=work, check=True)
    subprocess.run([compiler, "-fsanitize=address,undefined", obj, archive, "-ldl", "-pthread", "-o", exe],
                   check=True)


def run(work, main, archive, fault=None):
    exe = work / "kept"
    link_native(work, fault, main, ["-std=c++20", "-O1", "-Wall", "-Wextra", "-Wno-unused-parameter",
                    "-fsanitize=address,undefined", "-DFREEINK_DEVICE_X3=1", "-DFREEINK_DRIVER_UC8253_X3=1",
                    "-DCONFIG_IDF_TARGET_ESP32C3=1", "-I", ".", "-I", HERE, "-I", ROOT / "lib/GfxRenderer",
                    "-I", ROOT / "lib/Memory", "-I", ROOT / "rust/crates/xp-ffi/include"], archive, exe)
    return subprocess.run([exe], capture_output=True, encoding="utf-8", timeout=60)


def build(work, fault=None):
    source = reader(fault)
    shipping(work, source)
    (work / "probe.rs").write_text(replace_once(
        (HERE / "probe.rs").read_text(), '#[path = "/kept.rs"]', f'#[path = "{work / "kept.rs"}"]'))
    archive = work / "probe.a"
    warnings = ["-Dwarnings"] if not fault else ["-Awarnings"]
    subprocess.run(["rustc", "--edition=2021", "--crate-type=staticlib", "-Cpanic=abort", *warnings,
                    *library(work, source), work / "probe.rs", "-o", archive], check=True, cwd=ROOT / "rust",
                   env={**os.environ, "WORK": str(work)})
    return run(work, HERE / "Kept.cpp", archive, fault)


def main(build, faults):
    with TemporaryDirectory(dir=Path.cwd()) as directory:
        result = build(Path(directory))
        if result.returncode:
            raise SystemExit(result.stdout + result.stderr)
        print(result.stdout, end="")
        if "--faults" in sys.argv[1:]:
            def reject(index):
                copy = Path(directory) / str(index)
                copy.mkdir()
                return build(copy, faults[index][1:]).returncode

            with ThreadPoolExecutor(4) as pool:
                for fault, code in zip(faults, pool.map(reject, range(len(faults)))):
                    assert code, f"accepted: {fault[0]}"
                    print(f"Rejected: {fault[0]}")


if __name__ == "__main__":
    main(build, FAULTS)
