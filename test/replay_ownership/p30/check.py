"""Drive the source of the screen through every kind of reader client and compare it with a model.

The renderer's record, the native calls that Rust uses and the pending baseline of the display are
the shipping text. The clients are scripts. Their own pages have tests in p18 to p29.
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
from test_popup_resource import definition, replace_once

RENDERER = ROOT / "lib/GfxRenderer/GfxRenderer.h"
READER = ROOT / "src/activities/reader/RustEpubResources.cpp"
ROWS = ROOT / "src/activities/boot_sleep/SleepRows.cpp"
ADAPTER = ROOT / "src/activities/RustActivityAdapter.cpp"
SIMPLE = ROOT / "src/components/SimpleScreenPresentation.cpp"
DISPLAY = ROOT / "freeink-sdk/libs/display/FreeInkDisplay"
HEADER, PANEL = DISPLAY / "include/FreeInkDisplay.h", DISPLAY / "src/FreeInkDisplay.cpp"
FAULTS = (
    ("a foreign owner clears the screen", RENDERER,
     "if (directSource.owner == owner) forgetPresentation(&directSource);", "forgetPresentation(&directSource);"),
    ("a closed owner stays on the screen", RENDERER,
     "if (directSource.owner == owner) forgetPresentation(&directSource);", "(void)owner;"),
    ("a direct source is not published", RENDERER, "    directSource = {owner, replay};\n", "    (void)owner, (void)replay;\n"),
    ("an overlay hides its root", RENDERER,
     "if (auto* overlay = OwnedPresentation::from(lastSource)) return overlay->root();", ""),
    ("an overlay is not released", RENDERER,
     "if (auto* old = OwnedPresentation::from(lastSource)) old->release();", ""),
    ("a receipt is not published by address", READER,
     "{ renderer.publishPresentation(source); }", "{ (void)source; }"),
    ("exit forgets nothing", READER, "{ renderer.forgetDirectPresentation(owner); }", "{ (void)owner; }"),
    ("the pending update is hidden", READER, "{ return display.pendingResidentBaseline(); }", "{ return nullptr; }"),
    ("the current source is the overlay", ADAPTER, "{ return renderer.presentationSource(); }",
     "{ return renderer.displayedSource(); }"),
    ("any slot is current", SIMPLE, "{ return renderer.presentationSource() == slot; }",
     "{ return renderer.presentationSource() || slot; }"),
    ("a settled update stays pending", HEADER,
     "return _refreshPending && _baselineFromSource ? _pendingBaseline : nullptr;", "return _pendingBaseline;"),
    ("an update is never released", PANEL, "  owner->release(owner);\n", ""),
    ("no update takes the baseline", PANEL, "if (!source || !_bus.hasResidentSource()) return false;",
     "if (!_bus.hasResidentSource()) return false;"),
)


def build(work, fault=None):
    def source(path):
        text = path.read_text()
        return replace_once(text, *fault[1:]) if fault and fault[0] == path else text

    renderer, reader, header, panel = (source(p) for p in (RENDERER, READER, HEADER, PANEL))
    start = renderer.index("  const PresentationSource* presentationSource() const {")
    (work / "publication.inc").write_text(renderer[start:renderer.index("#endif", start)])
    deferred = header.index("  struct DeferredBaseline {")
    (work / "baseline.h.inc").write_text(header[deferred:header.index("  bool setResidentTextSource(", deferred)])
    (work / "baseline.cpp.inc").write_text("\n".join([
        definition(panel, "void FreeInkDisplay::finishResidentBaseline("),
        definition(panel, "bool freeink::FreeInkDisplay::deferResidentBaseline(")]))
    (work / "leaves.inc").write_text("\n".join([
        definition(reader, 'extern "C" void xp_native_source_publish('),
        definition(reader, 'extern "C" void xp_native_source_forget('),
        definition(reader, 'extern "C" HalDisplay::DeferredBaseline* xp_native_pending_baseline('),
        definition(source(ROWS), 'extern "C" void xp_native_replay_publish('),
        definition(source(ROWS), 'extern "C" const PresentationSource* xp_native_sleep_displayed('),
        definition(source(ROWS), 'extern "C" void xp_native_sleep_unpublish('),
        definition(source(ADAPTER), 'extern "C" const PresentationSource* xp_native_recorded_source('),
        definition(source(SIMPLE), 'extern "C" bool xp_native_simple_current(')]) + "\n")
    exe = work / "clients"
    subprocess.run([os.environ.get("CXX", "c++"), "-std=c++20", "-O1", "-Wall", "-Wextra", "-Wno-unused-parameter",
                    "-fsanitize=address,undefined", "-DFREEINK_DEVICE_X3=1", "-DEINK_DISPLAY_SINGLE_BUFFER_MODE=1",
                    "-DFREEINK_DRIVER_UC8253_X3=1", "-DCONFIG_IDF_TARGET_ESP32C3=1", "-I", work,
                    "-I", ROOT / "lib/GfxRenderer", "-I", ROOT / "rust/crates/xp-ffi/include",
                    HERE / "Clients.cpp", "-o", exe], check=True)
    return subprocess.run([exe], capture_output=True, encoding="utf-8", timeout=60)


if __name__ == "__main__":
    with TemporaryDirectory() as directory:
        result = build(Path(directory))
        if result.returncode:
            raise SystemExit(result.stdout + result.stderr)
        print(result.stdout, end="")
        if "--faults" in sys.argv[1:]:
            def reject(index):
                copy = Path(directory) / str(index)
                copy.mkdir()
                return build(copy, FAULTS[index][1:]).returncode

            with ThreadPoolExecutor(4) as pool:
                for fault, code in zip(FAULTS, pool.map(reject, range(len(FAULTS)))):
                    assert code, f"accepted: {fault[0]}"
                    print(f"Rejected: {fault[0]}")
