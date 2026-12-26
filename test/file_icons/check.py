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
THEME = SRC / "components/UITheme.cpp"


def native():
    get = definition(THEME.read_text(), "UIIcon UITheme::getFileIcon(")
    callback = "[](const char* name, int16_t* width)"
    return "\n".join([get, "constexpr auto files = " + definition(FILES.read_text(), callback) + ";",
                      "constexpr auto library = " + definition(LIBRARY.read_text(), callback) + ";", ""])


def assets(work, choice):
    helpers = (ROOT / "lib/FsHelpers/FsHelpers.cpp").read_text()
    enum = definition((SRC / "components/themes/BaseTheme.h").read_text(), "enum UIIcon {")
    lookup = definition((SRC / "components/UiAppHelpers.h").read_text(), "inline freeink::ui::BitmapRef listIconFor(")
    masks = re.findall(r"\{icon_folder_\d+_bits,[^}]+}", FILES.read_text())
    assert len(masks) == 2
    buffered = re.search(r"listIconFor\(static_cast<UIIcon>\(\*text\), \d+\)", LIBRARY.read_text())[0]
    (work / "assets.inc").write_text("\n".join([
        enum + ";", "namespace FsHelpers {",
        helpers[helpers.index("bool checkFileExtension("):helpers.index("bool hasReflowableBookExtension(")],
        "}", lookup,
        "auto buffered(const uint8_t* text) { return " + buffered + "; }",
    ]))
    (work / "Icon.h").write_text("namespace freeink { struct Icon { int w,h,baseline; const uint8_t* bits; }; }")
    (work / "physical.inc").write_text('extern "C" const Physical XP_FILES_PHYSICAL = {oldFiles, ' +
                                       ",".join(masks) + "};")
    (work / "choice.inc").write_text(choice)
    subprocess.run([os.getenv("CXX", "c++"), "-std=c++20", "-I", work, "-I", SRC / "components/icons",
                    "-c", HERE / "masks.cpp", "-o", work / "masks.o"], check=True)


def row_code():
    view = (APP / "files/presentation.rs").read_text()
    paint = (APP / "files/device/paint.rs").read_text()
    library = (APP / "library_list/session/rows.rs").read_text()
    text = (CORE / "text.rs").read_text()
    utf8 = (CORE / "utf8.rs").read_text()
    block = definition(library, "if !folded {")
    return "\n".join([
        "mod utf8 {", *(definition(utf8, "pub fn " + name + "(") for name in ("next", "encode", "compose_in_place")),
        "}", "mod text {", definition(text, "pub fn combining("), definition(text, "pub fn compose_pair("),
        re.search(r"static COMPOSE:.*?\n\];", text, re.S)[0], "}",
        definition(view, "fn dot("), "impl<'a> View<'a> {", definition(view, "pub fn label(self,"),
        definition(view, "pub fn extension(self,"), "}",
        "impl Fonts {", definition(paint, "fn icon_width("), definition(paint, "fn icon(&self,"), "}",
        definition(paint, "unsafe fn icon_bits("), definition(paint, "unsafe fn numbered_icon("),
        definition(paint, "fn bytes("),
        "unsafe fn buffered(label: Wire) -> *const u8 {",
        paint[paint.index("let id = (XP_FILES_PHYSICAL.icon)(label.data"):paint.index("icons::file(bits,")],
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
    records = subprocess.check_output([binary])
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
    choice = native()
    assert choice == (HERE / "legacy.inc").read_text()
    code = row_code()
    assets(work, choice)
    assert trace(work, code) == golden
    print(*golden, sep="\n")
    for label, before, after in [
        ("kind", "return Image;", "return Text;"),
        ("width", "->w : 0", "->w + 1 : 0"),
        ("EPUB", "return Book;", "return FsHelpers::hasEpubExtension(filename) ? Text : Book;"),
    ]:
        assert before in choice
        assets(work, choice.replace(before, after))
        failed = [a.split()[:2] for a, b in zip(golden, trace(work, code)) if a != b]
        assert len(failed) == (2 if label == "width" else 4), failed
        print("caught", label, failed)
    assets(work, choice)
    for before, after in [("row.width = 0;", "row.width = if folded { 32 } else { 0 };"), ("out[0] = b'[';", "out[0] = b']';")]:
        assert before in code
        faults = trace(work, code.replace(before, after))
        assert sum(a != b for a, b in zip(golden, faults)) == 2
        print("caught", after)


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as temp:
        verify(Path(temp))
