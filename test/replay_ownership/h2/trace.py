"""Link the native reader action owner to the Rust sleep consumer and compare with 3de103838."""
import argparse
import difflib
import os
from pathlib import Path
import re
import subprocess
import sys
from tempfile import TemporaryDirectory

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[2]
FIXTURE = ROOT / "test/dictionary_ui"
REFERENCE = HERE.parent / "reference"
sys.path.insert(0, str(FIXTURE))
import popup_recording
from test_popup_resource import definition, replace_once


def extract(work):
    # Share the popup recorder's renderer, font and plan doubles. Its paintRows
    # ignores the page, so use the production painter and pass it the real raster.
    popup_recording.generate(work)
    fixture = (FIXTURE / "PopupRecording.cpp").read_text()
    fixture = fixture[:fixture.index("static void admissionChecks()")]
    fixture = replace_once(fixture, definition(fixture, "bool prepareRaster("),
                           '#include "Raster.h"')
    fixture = replace_once(fixture, definition(fixture, "bool paintRows("),
                           "bool paintRows(uint8_t*, int, int);")
    (work / "fixture.inc").write_text(fixture)

    components = ROOT / "src/components"
    frame = (components / "ListBandPresentation.cpp").read_text()
    labels = (REFERENCE / "ReaderActionPresentation.h").read_text()
    action = (REFERENCE / "ReaderActionPresentation.cpp").read_text()
    sleep = (ROOT / "src/activities/boot_sleep/SleepRows.cpp").read_text()
    return "\n".join([
        definition(frame, "bool ListBandPresentation::paintRows("),
        "#define XP_HOME_BAND_TEST",
        definition(frame, "bool ListBandPresentation::install("),
        definition(frame, "ListBandPresentation::~ListBandPresentation("),
        "#undef XP_HOME_BAND_TEST",
        definition(labels, "struct ReaderActionLabels {") + ";",
        definition(labels, "struct ReaderActionPresentation {") + ";",
        definition(action, "Frame::Popup message("),
        definition(action, "bool ReaderActionPresentation::prepare("),
        definition(action, "struct ReaderActionPresentation::Active {") + ";",
        definition(action, "struct ReaderActionPresentation::Detached {") + ";",
        definition(action, "bool ReaderActionPresentation::replay("),
        definition(sleep, 'extern "C" bool xp_native_sleep_capture('),
    ])


def run(work, target, source):
    (work / "native.inc").write_text(source)
    obj = work / "native.o"
    binary = work / "rows"
    subprocess.run([os.environ.get("CXX", "c++"), "-std=c++20", "-DFREEINK_DEVICE_X3=1",
                    "-I", work, "-I", HERE, "-I", ROOT / "src", "-I", ROOT / "lib/GfxRenderer",
                    "-I", ROOT / "rust/crates/xp-ffi/include", "-c", HERE / "RowTrace.cpp",
                    "-o", obj], check=True)
    subprocess.run(["rustc", "--edition=2021", "--cfg", 'feature="display-uc8253"',
                    HERE / "rows.rs", "-L", target / "deps", "--extern", f"xp_ui={target / 'libxp_ui.rlib'}",
                    "-C", f"link-arg={obj}", "-C", "link-arg=-lc++" if sys.platform == "darwin"
                    else "link-arg=-lstdc++", "-o", binary], check=True)
    result = subprocess.run([binary], capture_output=True, text=True, timeout=10)
    # The host ABI changes allocation sizes. Keep allocation kind and order.
    tokens = {"O": "owner", "A": "array", "P": "plan", "U": "publish", "H": "height"}
    actual = re.sub(r"[OAP][0-9]+|[UH]|W[0-9]+",
                    lambda m: " " + tokens.get(m[0][0], m[0]), result.stdout)
    return result, actual


def mutations(work, target, source, expected):
    # Compile each change separately. Require a specific trace or assertion,
    # so a compiler error or unrelated crash cannot count as a rejection.
    refresh = "request.refresh(renderer);"
    faults = [
        ("early free", "self.page.releasePixels();", "self.page.releasePixels(); self.page.reset();",
         "repeat preparation"),
        ("stale repeat width", "self.renderer.setOrientation(self.orientation);",
         "self.renderer.setOrientation(self.orientation); self.renderer.measured = 113;",
         "repeat prepare owner array array plan W113"),
        ("missing second layer", "i < popupCount; ++i", "i < popupCount && i == 0; ++i", "byte 0"),
        ("missing parent", "if (raster && !raster(rasterOwner, t)) return false;",
         "memset(dest, 0xff, t.bufferLen);", "byte 0"),
        ("extra refresh", refresh, refresh + refresh, "install refresh refresh"),
        ("publish on refusal", "!frame->install())\n      return false;",
         "!frame->install()) { renderer.publishPresentation(root.owner, root.replay); return false; }",
         "install publish refused"),
    ]
    for name, old, new, signal in faults:
        result, trace = run(work, target, replace_once(source, old, new))
        observed = result.stderr if result.returncode else trace
        if signal not in observed or signal in expected or trace == expected:
            raise AssertionError(f"{name} did not fail as expected\n{observed}")
        print(f"Rejected {name} ({signal})")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("target", type=Path, help="dictionary_ui/examples/debug")
    parser.add_argument("--mutations", action="store_true", help="also prove fault detection in temporary copies")
    args = parser.parse_args()
    with TemporaryDirectory() as temp:
        work = Path(temp)
        source = extract(work)
        result, actual = run(work, args.target, source)
        if result.returncode:
            sys.stderr.write(result.stderr)
            result.check_returncode()
        expected = (HERE / "trace.txt").read_text()
        if actual != expected:
            sys.stderr.writelines(difflib.unified_diff(expected.splitlines(True), actual.splitlines(True),
                                                       "3de103838", "live"))
            raise SystemExit(1)
        print("Live reader and detached Rust sleep rows matched the parent trace")
        if args.mutations:
            mutations(work, args.target, source, expected)


if __name__ == "__main__":
    main()
