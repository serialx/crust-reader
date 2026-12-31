"""Compile the Files and Library row boundaries with both native mask sources."""
import hashlib
import os
from pathlib import Path
import re
import subprocess
import sys
import tempfile

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[1]
sys.path.insert(0, str(ROOT / "test"))
from reader_lifecycle.extract import definition

APP = ROOT / "rust/crates/xp-ffi/src/app"
CORE = ROOT / "rust/crates/xp-core/src"
SRC = ROOT / "src"
FILES = SRC / "activities/home/FilesPhysical.cpp"
LIBRARY = SRC / "activities/library/LibraryPhysical.cpp"


def assets(work, choice):
    helpers = (ROOT / "lib/FsHelpers/FsHelpers.cpp").read_text()
    enum = definition((SRC / "components/themes/BaseTheme.h").read_text(), "enum UIIcon {")
    lookup = definition((SRC / "components/UiAppHelpers.h").read_text(), "inline freeink::ui::BitmapRef listIconFor(")
    mask = definition(FILES.read_text(), 'extern "C" const uint8_t* xp_browser_mask(')
    buffered = re.search(r"listIconFor\(static_cast<UIIcon>\(\*text\), \d+\)", LIBRARY.read_text())[0]
    (work / "assets.inc").write_text("\n".join([
        enum + ";", "namespace FsHelpers {",
        helpers[helpers.index("bool checkFileExtension("):helpers.index("bool hasReflowableBookExtension(")],
        "}", lookup,
        "auto buffered(const uint8_t* text) { return " + buffered + "; }",
    ]))
    (work / "Icon.h").write_text("namespace freeink { struct Icon { int w,h,baseline; const uint8_t* bits; }; }")
    (work / "physical.inc").write_text("#define FREEINK_DEVICE_X3 1\n" + mask)
    (work / "choice.inc").write_text(choice)
    subprocess.run([os.getenv("CXX", "c++"), "-std=c++20", "-I", work, "-I", SRC / "components/icons",
                    "-c", HERE / "masks.cpp", "-o", work / "masks.o"], check=True)


def row_code():
    view = (APP / "files/presentation.rs").read_text()
    displayed = (APP / "epub/children/displayed.rs").read_text()
    widget = (APP / "library_list/session/browser_widget.rs").read_text()
    paint = (APP / "files/device/paint.rs").read_text()
    library = (APP / "library_list/session/rows.rs").read_text()
    text = (CORE / "text.rs").read_text()
    utf8 = (CORE / "utf8.rs").read_text()
    block = definition(library, "if !folded {")
    app = (APP / "mod.rs").read_text()
    home = (APP / "home_books.rs").read_text()
    paths = (ROOT / "rust/crates/crust-app/src/book_path.rs").read_text()
    residual = (CORE / "book/residual.rs").read_text()
    return "\n".join([
        "use crate as application;",
        "mod abi {pub type BookKind = u8; pub const BOOK_REFLOWABLE: u8 = 0; pub const BOOK_XTC: u8 = 1;}",
        "mod book_path {", definition(paths, "pub enum BookKind"), definition(paths, "pub fn book_kind("),
        definition(paths, "pub fn image_path("), "}", "use book_path::image_path;",
        "mod home_books { use crate::abi; use crate as crust_app;", definition(home, "pub fn book_kind("), "}",
        "mod xp_core { pub mod book { pub mod residual {", definition(residual, "pub fn extension("), "}}}",
        definition(app, "fn file_icon("),
        "mod utf8 {", *(definition(utf8, "pub fn " + name + "(") for name in ("next", "encode", "compose_in_place")),
        "}", "mod text {", definition(text, "pub fn combining("), definition(text, "pub fn compose_pair("),
        re.search(r"static COMPOSE:.*?\n\];", text, re.S)[0], "}",
        definition(view, "fn dot("), "impl<'a> View<'a> {", definition(view, "pub fn label(self,"),
        definition(view, "pub fn extension(self,"), "}",
        "impl Fonts {", definition(paint, "fn icon_width("), definition(paint, "fn icon(&self,"), "}",
        definition(widget, "fn numbered_icon("),
        "unsafe fn icon_bits(label: *const u8, size: u16) -> *const u8 {",
        "let id = " + definition(displayed, "let id = if self.kind == FILES {").split("{", 1)[1].split("}")[0]
        .replace("crate::app::", "application::") + "; numbered_icon(id, size) }",
        definition(paint, "fn bytes("),
        "unsafe fn buffered(label: Wire) -> *const u8 {",
        "let bytes = CStr::from_ptr(label.data.cast()).to_bytes();",
        paint[paint.index("let id = application::file_icon(bytes)"):paint.index("icons::file(bits,")],
        "bits } else { ptr::null() } }",
        "impl Entry {", definition(library, "pub fn row("), definition(library, "pub fn text("), "}",
        "fn populate(row: &mut Entry, folded: bool, by_author: bool) {",
        library[library.index("row.icon = 0;"):library.index("let handle = i as u32")],
        block, "}",
    ])


def trace(work, code):
    (work / "row.inc").write_text(code)
    binary = work / "rows"
    subprocess.run(["rustc", "--edition=2021", str(HERE / "rows.rs"), "-C", f"link-arg={work}/masks.o",
                    "-C", "link-arg=-lc++" if sys.platform == "darwin" else "link-arg=-lstdc++", "-o", binary],
                   env=dict(os.environ, OUT_DIR=str(work)), check=True)
    return binary


def hashes(binary, *args):
    records = subprocess.check_output([binary, *args])
    lines = []
    for kind in ("Files", "Library", "Folded"):
        for path in ("retained", "buffered"):
            prefix = f"{kind} {path} ".encode()
            rows = [row for row in records.splitlines() if row.startswith(prefix)]
            assert rows
            digest = hashlib.sha256(b"\n".join(rows)).hexdigest()
            lines.append(f"{kind} {path} {len(rows)} {digest}")
    return lines


def verify(work):
    golden = (HERE / "parent.txt").read_text().splitlines()
    assets(work, (HERE / "legacy.inc").read_text())
    code = row_code()
    binary = trace(work, code)
    assert hashes(binary, "legacy") == hashes(binary) == golden
    print(*golden, sep="\n")
    width = definition(code, "fn icon_width(")
    for label, before, after, groups in [
        ("kind", "image_path(name) => 3", "image_path(name) => 2", 4),
        ("width", width, width.replace("24", "25"), 2),
        ("EPUB", '!extension(name, b".epub")', '!extension(name, b".bogus")', 4),
        ("folded", "row.width = 0;", "row.width = if folded { 32 } else { 0 };", 2),
        ("label", "out[0] = b'[';", "out[0] = b']';", 2),
        ("mask", "xp_browser_mask(id, size)", "xp_browser_mask(if (1..=5).contains(&id) { id % 5 + 1 } else { id }, size)", 3),
    ]:
        assert before in code
        faults = hashes(trace(work, code.replace(before, after)))
        failed = [a.split()[:2] for a, b in zip(golden, faults) if a != b]
        assert len(failed) == groups, failed
        print("caught", label, failed)


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as temp:
        verify(Path(temp))
