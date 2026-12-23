"""Compare the widget and SDK against the Rust replay in draw order."""
from difflib import unified_diff
from hashlib import sha256
import os
from pathlib import Path
import subprocess
import sys
from tempfile import TemporaryDirectory

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[2]
SDK = ROOT / "freeink-sdk/libs/ui/FreeInkUI"
# Ordered SDK trace at 5111c231b, including clipped calls and the six slot decisions.
PARENT = "9a89aaf9df502682ad4812afcd62be74280b31d6183648a2a9e8322d70633b0c"
sys.path.insert(0, str(ROOT / "test/reader_lifecycle"))
from test_popup_resource import definition


def extract(build):
    header = (ROOT / "src/components/OptionPopup.h").read_text()
    source = (ROOT / "src/components/OptionPopup.cpp").read_text()
    widget = [definition(header, s) for s in (
        "size_t optionCount() const { return ownedStrings", "const char* caption() const { return title",
        "const char* subject() const { return headline", "const char* body() const { return message",
        "const char* optionLabel(unsigned i) const { return ownedStrings", "int updateWindow(", "void paintFrozenDialog(",
        "template <bool frozen>\n  void paintDialog(", "template <bool frozen, class Content,")]
    (build / "widget.inc").write_text("\n".join(widget))
    saved = definition(header, "class SavedOptionDialog {") + ";"
    methods = [definition(source, s) for s in (
        "void OptionPopup::paintFrozen(", "std::unique_ptr<SavedOptionDialog> SavedOptionDialog::capture(",
        "void SavedOptionDialog::paint(")]
    methods[1] = methods[1].replace("makeUniqueNoThrow<", "allocate<")
    (build / "saved.inc").write_text("\n".join([saved, *methods]))
    # Isolate the option proposal before any list submission or refresh.
    listing = ROOT / "src/components/ListBandPresentation"
    submit = definition(listing.with_suffix(".cpp").read_text(), "bool ListBandPresentation::submitPopup(")
    (build / "popup.inc").write_text(definition(listing.with_suffix(".h").read_text(), "struct Popup {") + ";")
    (build / "proposal.inc").write_text(definition(submit, "if (request.options) {"))


def run(build):
    extract(build)
    rustc = ["rustc", "--edition=2021"]
    loans = build / "libloans.a"
    subprocess.run([*rustc, "--crate-type=staticlib", "-Cpanic=abort", "--cfg", "x3",
                    HERE.parent / "h4/probe.rs", "-o", loans], check=True)
    native = build / "native"
    subprocess.run([os.environ.get("CXX", "c++"), "-std=c++20", "-UNDEBUG", "-DFREEINK_DEVICE_X3=1",
                    "-I", build, "-I", ROOT / "lib/GfxRenderer", "-I", ROOT / "lib/Memory",
                    "-I", ROOT / "rust/crates/xp-ffi/include", "-I", SDK / "include",
                    HERE / "Options.cpp", SDK / "src/FreeInkUI.cpp", loans, "-ldl", "-pthread", "-o", native], check=True)
    rust = build / "rust"
    subprocess.run([*rustc, "-Dwarnings", HERE / "probe.rs", "-o", rust], check=True)
    expected, actual = [subprocess.check_output([exe], encoding="utf-8", timeout=10).splitlines(True)
                        for exe in (native, rust)]
    if expected != actual:
        raise SystemExit("".join(unified_diff(expected, actual, "OptionPopup", "Rust")))
    if sha256("".join(expected).encode()).hexdigest() != PARENT:
        raise SystemExit("option trace changed from 5111c231b")
    print(f"Matched {len(actual)} ordered option events")
    dialogs(build)


def dialogs(build):
    """Compare the firmware's dialog with the SDK's, then prove that a change is seen."""
    header = (ROOT / "src/components/OptionDialogPaint.h").read_text()
    faults = {"": ("", ""), "hit": ("frame.device().minTouchSize", "0"), "draw": ("dialog.pillRadius)", "0)"),
              "height": ("messageStyle(dialog), 0)", "messageStyle(dialog), dialog.gap)")}
    for name, (old, new) in faults.items():
        if name and header.count(old) != 1:
            raise SystemExit(f"dialog fault anchor changed: {name}")
        work = build / f"dialog-{name}"
        work.mkdir()
        (work / "OptionDialogPaint.h").write_text(header.replace(old, new) if name else header)
        subprocess.run([os.environ.get("CXX", "c++"), "-std=c++20", "-UNDEBUG", "-I", work, "-I", SDK / "include",
                        HERE / "Dialog.cpp", SDK / "src/FreeInkUI.cpp", "-o", work / "dialog"], check=True)
        result = subprocess.run([work / "dialog"], stdout=subprocess.PIPE, text=True, timeout=30)
        if bool(name) != (result.returncode != 0):
            raise SystemExit(f"dialog comparison, fault {name or 'none'}: exit {result.returncode}\n{result.stdout[:4000]}")
        if not name:
            print(result.stdout, end="")


if __name__ == "__main__":
    with TemporaryDirectory() as directory:
        run(Path(directory))
