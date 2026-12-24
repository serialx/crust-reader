"""Put popups above each kind of source with the shipping popup layer.

The layer (app/scene/overlay.rs, app/scene/kept.rs), the native list frame and its contract with the layer
(ListBandPresentation.cpp), the renderer's record and PresentationSource.h are the shipping text. Fonts, plans
and the panel are doubles: a picture is one byte that every popup changes. Sources.cpp names the four sources.
With --faults, also check that seeded defects in the shipping text fail.
"""
import os
from pathlib import Path
import subprocess
import sys
from tempfile import TemporaryDirectory

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parent))
from p24 import check as p24  # noqa: E402
from p24.check import p23, replace_once  # noqa: E402
from library import APP, OVERLAY, ROOT, library  # noqa: E402

LIST = ROOT / "src/components/ListBandPresentation.cpp"
KEPT = APP / "scene/kept.rs"
CONTRACT = ("bool ListBandPresentation::reproducesOriginal(", "PresentationSource* ListBandPresentation::publishRecord(",
            "bool ListBandPresentation::take(", "bool ListBandPresentation::sendPopup(",
            "bool ListBandPresentation::lend(", "bool ListBandPresentation::finish(",
            'extern "C" bool xp_native_list_frame(')
TAKEN = "    above.frame = taken(rows);\n    if !above.frame.is_null() {\n"
FAULTS = (
    # The fault of the prototype: every source got a request to give its frame away, with a stack address in
    # place of the option widget, and a source that refused it never got the popup.
    ("a request to take the frame reaches every source", OVERLAY, TAKEN,
     "    let take = Request {\n        message: ptr::null(),\n        bounds: above.request.bounds,\n        progress: 0,\n"
     "        refresh: above.request.refresh,\n        options: context,\n    };\n"
     "    if (*rows).popup.is_some_and(|popup| popup((*rows).owner, ptr::from_ref(&take).cast())) {\n"),
    ("a source that keeps its frame gets no popup", OVERLAY, TAKEN, TAKEN.replace("!above.frame.is_null()", "true")),
    ("the frame of the viewer is taken", LIST, "  return frame.taken = frame.outlivesRoute();", "  return frame.taken = true;"),
    ("the frame of another owner is taken", LIST, "  if (rows.popup != popup) return false;\n", ""),
    ("a taken frame ends with its route", LIST, "  if (frame->taken) (void)frame.release();\n", ""),
    ("no frame is taken", LIST, "  return frame.taken = frame.outlivesRoute();", "  return false;"),
    ("a sent frame leaks", LIST, "  std::unique_ptr<ListBandPresentation> frame(taken);\n  return frame->submitPopup(request);",
     "  return taken->submitPopup(request);"),
    ("a lent frame has no popups", LIST, "  if (!frame->restorePopups()) return false;\n  frame->lendRows",
     "  frame->popupsDeferred = false;\n  frame->lendRows"),
    ("a copied list has no popups", LIST, "return frame->restorePopups() && frame->releaseDetachedRows(rows);",
     "return frame->releaseDetachedRows(rows);"),
    ("a copied list is not finished", OVERLAY, "(!snap.parent.defer\n            ||", "(true\n            ||"),
    ("a lent source is visited twice", OVERLAY, "    if !loan.frame.is_null() {\n        xp_native_list_frame(Step::Lend",
     "    {\n        visit.unwrap()(context, ptr::null_mut());\n        xp_native_list_frame(Step::Lend"),
    ("a label in RAM is drawn in place", OVERLAY, "            && lasting\n", ""),
    ("a copied label keeps its old address", OVERLAY, "                item.data = at;\n", ""),
    ("a refused provided source gets a layer", OVERLAY, "            _ => Err(NO_SOURCE),", "            _ => show(app, request),"),
    ("a refusal is silent", OVERLAY, "    if let Err(reason) = drawn {\n        super::list::log_failure(reason);\n    }\n", ""),
    ("a refused popup changes the shown source", OVERLAY, "    if snap.ok_or(NO_ROWS)?.send(request) {",
     "    xp_native_source_publish(layer.source());\n    if snap.ok_or(NO_ROWS)?.send(request) {"),
    ("a bar of the same box is a second bar", OVERLAY, "let update = bar && keep != 0 && old", "let update = false && old"),
    ("a cleared screen is copied", OVERLAY, "white: old.is_some_and(|o| o.clear || o.white)", "white: false"),
    ("a covered label stays", OVERLAY, "                keep -= 1;\n", "                break;\n"),
    ("the popup keeps the orientation of the moment", OVERLAY,
     "        (app.epub.render_orientation)(layer.orientation);\n", ""),
    ("the wire has the polarity of the picture", OVERLAY, "    if snap.inverted {\n", "    if false {\n"),
    ("the lock stays", OVERLAY, "        (app.runtime.render_unlock)(token);\n", ""),
    ("the owner of a popup leaks", KEPT, "        ((*(*head).operations).destroy)(head)\n", ""),
)


def build(work, fault=None):
    def text(path):
        value = path.read_text()
        return replace_once(value, *fault[1:]) if fault and fault[0] == path else value

    work = work.resolve()
    p23.extract(work, ())
    (work / "frame.inc").write_text(p24.frame(text, *CONTRACT))
    archive = work / "popup.a"
    subprocess.run(["rustc", "--edition=2021", "--crate-type=staticlib", "-Cpanic=abort", *library(work, text),
                    HERE / "probe.rs", "-o", archive], check=True, cwd=ROOT / "rust")
    exe = work / "sources"
    subprocess.run([os.environ.get("CXX", "c++"), "-std=c++20", "-O1", "-UNDEBUG", "-fsanitize=address,undefined",
                    "-DFREEINK_DEVICE_X3=1", "-DFREEINK_DRIVER_UC8253_X3=1", "-DCONFIG_IDF_TARGET_ESP32C3=1",
                    "-I", work, "-I", p23.HERE, "-I", p24.HERE, "-I", ROOT / "src/components", "-I", ROOT / "lib/Memory",
                    "-I", ROOT / "lib/GfxRenderer", "-I", ROOT / "rust/crates/xp-ffi/include", HERE / "Sources.cpp",
                    archive, "-ldl", "-pthread", "-o", exe], check=True)
    return subprocess.run([exe], capture_output=True, encoding="utf-8", timeout=60)


if __name__ == "__main__":
    from kept.check import main

    main(build, FAULTS)
