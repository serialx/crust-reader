"""Compare the shipping toolbar receipt with the Rust recipe on the C3 layout.

The receipt, plan recording and preparation order come from RustEpubResources.cpp and the
attempt loop from toolbar_bands.rs. native.golden keeps the native trace for the time after
row 27 removes that C++ code.
"""
from difflib import unified_diff
import os
from pathlib import Path
import subprocess
import sys
from tempfile import TemporaryDirectory

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[2]
sys.path.insert(0, str(ROOT / "test/reader_lifecycle"))
from test_popup_resource import definition, replace_once

NATIVE = ROOT / "src/activities/reader/RustEpubResources.cpp"
DRIVER = ROOT / "rust/crates/xp-ffi/src/app/epub/toolbar_bands.rs"
FLAGS = ["-std=c++20", "-UNDEBUG", "-DFREEINK_DEVICE_X3=1",
         "-I", ROOT / "lib/GfxRenderer", "-I", ROOT / "rust/crates/xp-ffi/include"]


def extract(work, source, driver):
    components = ROOT / "src/components"
    receipt = definition(source, "struct ToolbarReceipt {")
    # Four-byte handles replace the stored pointers. No other line of the receipt changes,
    # except the direct rows, which belong to row 27.
    for before, after in (
            ("      const char* label;\n", "      Ptr32<const char> label;\n"),
            ("  PresentationSource source;\n  void* reader;\n  const OptionPopup* dialog;\n  const Command* commands;\n",
             "  NativeSource source;\n  Ptr32<void> reader;\n  Ptr32<const OptionPopup> dialog;\n"
             "  Ptr32<const Command> commands;\n"),
            ("item->source = {item, replay};", "item->source = {item, ::replay};"),
            ("reinterpret_cast<const uint8_t*>(chapter->label)",
             "reinterpret_cast<const uint8_t*>(static_cast<const char*>(chapter->label))"),
            ("const auto* value = r.receipt", "const char* value = r.receipt"),
            (definition(receipt, "struct Detached {") + ";\n", ""),
            (definition(receipt, "bool directRows("),
             "bool directRows(PresentationSource::Use, void*, DetachedRows*, bool);")):
        receipt = replace_once(receipt, before, after)
    if source.count("static_assert(sizeof(ToolbarReceipt) == 36);") != 1:
        raise ValueError("The receipt size check moved")
    prepare = definition(source, 'extern "C" void* xp_native_toolbar_prepare(')
    start = prepare.index("    const XpUiRecorder resources{")
    last = "    if (!item) return nullptr;\n"
    capture = prepare[start:prepare.index(last) + len(last)]
    capture = replace_once(capture, "xp_epub_toolbar_image_state(page)", "p26_image()")
    guard = "    if (stagedBytes >= planBudget) return nullptr;\n    auto layers = makeUniqueNoThrow<Layers>();\n"
    if prepare.count(guard + capture[:20]) != 1:
        raise ValueError("The budget check no longer precedes the layers")
    (work / "native.inc").write_text("\n".join([
        definition((components / "ReaderActionPresentation.h").read_text(), "struct ReaderActionLabels {") + ";",
        definition((components / "ListBandPresentation.h").read_text(), "class UiPlanMetrics {") + ";",
        definition(source, "struct ToolbarPlan {") + ";", receipt + ";",
        "static_assert(sizeof(ToolbarReceipt) == 36);",
        'extern "C" uint32_t p26_image();',
        "static ToolbarReceipt* prepareReceipt(void* owner, const XpUiScene* scene, const XpUiPaint* paint,\n"
        "    const OptionPopup* popup, const ReaderActionLabels* labels, size_t planBudget, size_t stagedBytes) {\n"
        "  struct Layers { void* page; ToolbarPlan overlay; };\n" + guard + capture + "  return item;\n}\n"]))
    (work / "driver.inc").write_text("impl EpubSession {\npub(super) " + definition(driver, "unsafe fn prepare_toolbar(") + "\n}\n")


def rustc(*args):
    subprocess.run(["rustc", "--edition=2021", "-Dwarnings", *args], check=True, cwd=ROOT / "rust")


def run(work, native=None, recipe=None, golden=True):
    extract(work, native or NATIVE.read_text(), DRIVER.read_text())
    for name in ("probe.rs", "device.rs", "driver.rs", "handles.rs"):
        text = (HERE / name).read_text().replace("../../../rust", str(ROOT / "rust"))
        (work / name).write_text(text)
    (work / "recipe.rs").write_text(recipe or (HERE / "recipe.rs").read_text())
    # The device pointers must produce the same layout as the host handles.
    rustc("--target", "riscv32imc-unknown-none-elf", "--crate-type=lib", "--emit=metadata",
          work / "device.rs", "-o", work / "libdevice.rmeta")
    library = work / "libprobe.a"
    rustc("--crate-type=staticlib", "-Cpanic=abort", "-Cdebug-assertions=on", work / "probe.rs", "-o", library)
    exe = work / "receipt"
    subprocess.run([os.environ.get("CXX", "c++"), *FLAGS, "-I", work, "-I", HERE, HERE / "Native.cpp", library,
                    "-ldl", "-pthread", "-o", exe], check=True)
    result = subprocess.run([exe], capture_output=True, encoding="utf-8", timeout=60)
    if result.returncode:
        raise SystemExit(result.stderr)
    if golden:
        expected = (HERE / "native.golden").read_text().splitlines(True)
        actual = result.stdout.splitlines(True)
        if expected != actual:
            raise SystemExit("".join(unified_diff(expected, actual, "native.golden", "native and Rust")))
    return result.stdout


if __name__ == "__main__":
    with TemporaryDirectory() as directory:
        print(run(Path(directory).resolve()).splitlines()[-1])
