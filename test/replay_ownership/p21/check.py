"""Compare the option popup owners: the live submit and deliver steps with the native ones, and
the page dialog with native.golden, the trace of OptionPopup::wrapRows from the parent of row 22."""
from concurrent.futures import ThreadPoolExecutor
from difflib import unified_diff
import os
from pathlib import Path
import subprocess
import sys
from tempfile import TemporaryDirectory

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[2]
sys.path.insert(0, str(HERE.parent))
from list_source import list_source
from p03.check import definition, replace_once

# The parent's ReaderOptionAccess::request, removed from RustEpubResources.cpp by row 21.
REQUEST = """
const auto request = [](const PresentationSource* source, const OptionPopup* popup, int32_t selected,
                        decltype(PopupRequest::refresh) refresh) {
  const Rect bounds{};
  struct Update { PopupRequest request; bool drawn = false; } update{{nullptr, bounds, selected, refresh, popup}};
  source->withPresentationRows([](void* p, PresentationRows& rows) {
    auto& update = *static_cast<Update*>(p);
    update.drawn = rows.popup && rows.popup(rows.owner, update.request);
  }, &update);
  return update.drawn;
};
"""
FAULTS = {
    "a skipped page rebuild": ("page.rs", "if !page.prepare() {", "if false {"),
    "an uncharged page plan": ("page.rs", "            page.plan_bytes(),\n", "            0,\n"),
    "a page plan left out of the size": ("page.rs", "page + f.bytes()", "f.bytes()"),
    "the orientation of the moment": ("page.rs", "            self.orientation,\n", "            white::orientation(),\n"),
    "live labels in a repeat": ("page.rs", "saved: self.saved,", "saved: ptr::null_mut(),"),
    "another highlight": ("page.rs", "selection: self.selection,", "selection: self.selection + 1,"),
    "kept page pixels": ("page.rs", "page.release_pixels();", ""),
    "a page released before the dialog": ("page.rs", "        self.frame = None;\n    }\n}", "        self.page = None;\n    }\n}"),
    "a dropped refusal": ("loan.rs", "return false;", "return true;"),
    "a missing release": ("rows.rs", "    (operations.release)(owner);\n", ""),
    "a wrong selection": ("rows.rs", "selection: (XP_EPUB_OPTIONS.rows.selection)(options)", "selection: 0"),
    "an unreported refusal": ("rows.rs", "update.drawn = popup(", "update.drawn = true | popup("),
}


def extract(work):
    header = (ROOT / "src/components/OptionPopup.h").read_text()
    source = (ROOT / "src/components/OptionPopup.cpp").read_text()
    (work / "widget.inc").write_text("\n".join(definition(header, s) for s in (
        "size_t optionCount() const { return ownedStrings", "const char* caption() const { return title",
        "const char* subject() const { return headline", "const char* body() const { return message",
        "const char* optionLabel(unsigned i) const { return ownedStrings")))
    saved = definition(header, "class SavedOptionDialog {") + ";"
    (work / "saved.inc").write_text(replace_once(saved, "  void paint(GfxRenderer&, int selection, bool hints = true) const;\n", ""))
    (work / "methods.inc").write_text(
        definition(source, "std::unique_ptr<SavedOptionDialog> SavedOptionDialog::capture(")
        .replace("makeUniqueNoThrow<", "allocate<"))
    (work / "request.inc").write_text(REQUEST)
    app = ROOT / "rust/crates/xp-ffi/src/app"
    listing = list_source()
    (work / "list.rs").write_text(listing[listing.index("pub(in crate::app) type Use"):
                                          listing.index("    fn freeink_x3_abandon_band")].replace("in crate::app", "crate") + "}\n")
    owner = (app / "stable_owner.rs").read_text()
    (work / "allocate.rs").write_text(
        definition(owner, "pub(crate) unsafe fn allocate<T>("))
    publication = (app / "epub/children/publication.rs").read_text()
    loan = publication[publication.index("pub struct Loan {"):publication.index("static ONCE:")]
    (work / "loan.rs").write_text(loan.replace("pub(super)", "pub(crate)"))
    (work / "rows.rs").write_text(replace_once(
        (app / "epub/option_popup/rows.rs").read_text(), '#[cfg(feature = "band-only")]\n', ""))
    (work / "page.rs").write_text((app / "epub/option_popup/page.rs").read_text())
    (work / "Options.cpp").write_text((HERE / "Options.cpp").read_text())


def rust(work, name, fault=None):
    code = {file: (work / file).read_text() for file in ("rows.rs", "page.rs", "loan.rs")}
    if fault:
        file, old, new = fault
        code[file] = replace_once(code[file], old, new)
    build = work / name
    build.mkdir()
    for file, text in code.items():
        (build / file).write_text(text)
    probe = (HERE / "probe.rs").read_text()
    for file in ("rows.rs", "page.rs"):
        probe = replace_once(probe, f'#[path = "/{file}"]', f'#[path = "{build / file}"]')
    probe = replace_once(probe, 'concat!(env!("WORK"), "/loan.rs")', f'"{build / "loan.rs"}"')
    (build / "probe.rs").write_text(probe)
    lib = build / "probe.a"
    subprocess.run(["rustc", "--edition=2021", "--crate-type=staticlib", "-Cpanic=abort", "-Awarnings",
                    build / "probe.rs", "-o", lib], check=True, env={**os.environ, "WORK": str(work)},
                   cwd=ROOT / "rust")
    exe = build / "probe"
    subprocess.run([os.environ.get("CXX", "c++"), work / "Options.o", lib, "-ldl", "-pthread", "-o", exe], check=True)
    return exe


def trace(exe, *args):
    result = subprocess.run([exe, *args], capture_output=True, text=True, timeout=10)
    return result.returncode, result.stdout.splitlines(True)


def run(work):
    extract(work)
    subprocess.run([os.environ.get("CXX", "c++"), "-std=c++20", "-UNDEBUG", "-DFREEINK_DEVICE_X3=1", "-I", work,
                    "-I", ROOT / "lib/GfxRenderer", "-I", ROOT / "lib/Memory",
                    "-I", ROOT / "rust/crates/xp-ffi/include", "-I", ROOT / "rust/crates/xp-display/include",
                    "-c", work / "Options.cpp", "-o", work / "Options.o"], check=True)
    exe = rust(work, "firmware")
    code, expected = trace(exe)
    if code:
        raise SystemExit(f"native owners failed: {code}")
    expected += (HERE / "native.golden").read_text().splitlines(True)
    code, actual = trace(exe, "rust")
    if code or expected != actual:
        raise SystemExit("".join(unified_diff(expected, actual, "native", "Rust")) + f"exit {code}")
    with ThreadPoolExecutor(4) as pool:
        traces = pool.map(lambda row: trace(rust(work, f"fault{row[0]}", row[1]), "rust"), enumerate(FAULTS.values()))
        for label, result in zip(FAULTS, traces):
            if result == (0, expected):
                raise SystemExit(f"accepted {label}")
            print(f"Rejected {label}")
    print(f"Matched {len(actual)} ordered option events")


if __name__ == "__main__":
    with TemporaryDirectory() as directory:
        run(Path(directory))
