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


# Handwritten before running draw. F = 65b393518^ FileBrowserActivity.cpp,
# L = 23b92ba25^ LibraryListActivity.cpp. The Library leaf owns bitmap and
# text painting. Observe the forwarded command, clip, text and header token.
EXPECTED = [
    "footer Back Open Up Down",        # F 916–918, 943–946
    "footer Home Select Up Down",      # F 916–918, 943–946
    "footer Home - - -",               # F 916–918, 943–946
    "delete 1 11 22 1",                # F 948–957
    "header 11 folder true",           # F 935–941
    "header 11 SD true",               # F 935–941
    "header 11 picker true",           # F 935–941
    "mask 4 24", "file true 11 22 1", # F 948–957, legacy.inc book
    "mask 4 24",                       # F 948–957, missing bitmap has no ink
    "text 1 11 22 row",               # F 959
    "end files",                       # F 923–930, no text for unknown resource
    "footer Back Toggle Up Down",      # L 1280–1284, 1306–1309
    "footer Home Select Search Down",  # L 1280–1284, 1306–1309
    "footer Back Open Search Down",    # L 1280–1284, 1306–1309
    "physical 80000210 5 11 22 Library 33", # L 1302–1305
    "physical 80000008 4 11 22 - 33",       # L 1315–1332
    "physical 4 4 11 22 book 33",          # L 1315–1332
    "physical 1 10 11 22 row 33",          # L 1334
]


DRAW = r"""
use std::{ffi::{c_void, CStr}, ptr};
mod xp_core { pub mod glyph { pub struct GlyphTarget; } }
mod xp_ui { pub mod scene {
    pub type Rect = i32;
    pub enum Kind { Bitmap = 4 }
    pub struct Command { pub resource:u32, pub rect:Rect, pub paint:u8, pub kind:u8 }
}}
use xp_ui::scene::Command;
mod abi {
    pub struct Text;
    impl Text {
        pub fn from_bytes(bytes:&[u8]) -> &str { std::str::from_utf8(bytes).unwrap() }
    }
    pub struct TerminatedText;
    impl TerminatedText {
        pub fn from_cstr(s:&std::ffi::CStr) -> &str {
            if s.is_empty() {"-"} else {s.to_str().unwrap()}
        }
    }
}
const STR_BACK:&str="Back";
const STR_OPEN:&str="Open";
const STR_SELECT:&str="Select";
const STR_HOME:&str="Home";
const STR_DIR_UP:&str="Up";
const STR_DIR_DOWN:&str="Down";
const STR_TOGGLE:&str="Toggle";
const STR_SEARCH:&str="Search";
#[derive(Clone, Copy)]
struct Services;
impl Services {
    fn translate_terminated(self, s:&str) -> &str {s}
    fn draw_footer(self, labels:&[&str;4]) {println!("footer {}", labels.join(" "))}
    unsafe fn draw_text(self, c:*const Command, clip:i32, label:&str) {
        println!("text {} {} {clip} {label}", (*c).resource, (*c).rect)
    }
}
struct App { resources:Services }
fn app()->App {App{resources: Services}}
mod app {
    pub mod header {
        pub fn reader(r:i32,s:&str,b:bool) {println!("header {r} {s} {b}")}
    }
    pub mod icons {
        pub fn draw(id:i32,r:i32,c:i32,p:u8) {println!("delete {id} {r} {c} {p}")}
        pub fn file(bits:*const u8,r:i32,c:i32,p:u8) {
            println!("file {} {r} {c} {p}",bits==&crate::MASK)
        }
    }
}
static MASK:u8=7;
std::thread_local! {static MISSING: std::cell::Cell<bool> = const {std::cell::Cell::new(false)};}
fn numbered_icon(id:u8,size:u16)->*const u8 {
    println!("mask {id} {size}");
    if MISSING.get() {ptr::null()} else {&MASK}
}
mod application {
    pub fn file_icon(name:&[u8])->u8 {if name==b"a.epub" {4} else {5}}
}
#[derive(Clone, Copy, Default)]
struct Feedback { back_home:u8, select_file:u8, has_rows:u8, confirm:u8, search:u8 }
fn command(resource:u32,kind:u8)->Command {Command{resource,kind,rect:11,paint:1}}
mod files {
    use super::*;
    const FOOTER:u32=0x80000103;
    const HEADER_FOLDER:u32=0x80000100;
    const HEADER_ROOT:u32=0x80000101;
    const HEADER_PICKER:u32=0x80000102;
    struct Binding<'a> {loan:&'a Loan}
    struct Loan {feedback:Feedback}
    fn text(_: *mut c_void, h:u32)->*const u8 {
        match h {
            HEADER_FOLDER=>c"folder", HEADER_ROOT=>c"SD", HEADER_PICKER=>c"picker",
            4=>c"a.epub", 1=>c"row", _=>return ptr::null(),
        }.as_ptr().cast()
    }
    // FILE_DRAW
    pub fn run() {
        let send = |h,k,back_home,select_file,has_rows| {
            let loan = Loan {feedback:Feedback{back_home,select_file,has_rows,..Default::default()}};
            let b = Binding{loan:&loan};
            unsafe {draw(ptr::from_ref(&b).cast_mut().cast(),ptr::null(),&command(h,k),22)}
        };
        send(FOOTER,5,0,0,1);
        send(FOOTER,5,1,1,1);
        send(FOOTER,5,1,0,0);
        send(0x80000008,4,0,0,1);
        for h in [HEADER_FOLDER,HEADER_ROOT,HEADER_PICKER] {send(h,5,0,0,1)}
        send(4,4,0,0,1);
        MISSING.set(true);
        send(4,4,0,0,1);
        send(1,10,0,0,1);
        send(999,10,0,0,1);
        println!("end files");
    }
}
mod library {
    use super::*;
    const FOOTER:u32=0x80000211;
    struct Binding {window:*const Window, header:i32}
    struct Window {feedback:Feedback}
    impl Window {
        fn text(&self,h:u32)->&str {
            match h {0x80000210=>"Library",4=>"book",1=>"row",_=>"-"}
        }
    }
    use super::app as current;
    struct Physical {draw: unsafe fn(*const Command,i32,&str,i32)}
    fn physical()->Physical {
        Physical {draw: |c,clip,s,header| unsafe {
            println!("physical {:x} {} {} {clip} {s} {header}", (*c).resource, (*c).kind, (*c).rect)
        }}
    }
    // LIBRARY_DRAW
    pub fn run() {
        let send = |h,k,back_home,confirm,search| {
            let window = Window{feedback:Feedback{back_home,confirm,search,..Default::default()}};
            let b = Binding{window:&window,header:33};
            unsafe {draw(ptr::from_ref(&b).cast_mut().cast(),ptr::null(),&command(h,k),22)}
        };
        send(FOOTER,5,0,0,0);
        send(FOOTER,5,1,1,1);
        send(FOOTER,5,0,2,1);
        for (h,k) in [(0x80000210,5),(0x80000008,4),(4,4),(1,10)] {send(h,k,0,0,0)}
    }
}
fn main() {files::run(); library::run()}
"""


def preview(work):
    signature = 'unsafe extern "C" fn draw('
    files = definition((APP / "files/device/paint.rs").read_text(), signature)
    library = definition((APP / "library_list/session/paint.rs").read_text(), signature)

    def run(f, lib):
        source = DRAW.replace("// FILE_DRAW", f).replace("// LIBRARY_DRAW", lib)
        binary = work / "preview"
        subprocess.run(["rustc", "--edition=2021", "-", "-o", binary],
                       input=source, text=True, check=True)
        return subprocess.check_output([binary], text=True).splitlines()

    actual = run(files, library)
    assert actual == EXPECTED, actual
    print("preview matched", len(actual), "events")
    for name, before, after in [
        ("back", "STR_HOME", "STR_BACK"),
        ("select", "STR_SELECT", "STR_OPEN"),
        ("empty", "labels[1..]", "labels[2..]"),
        ("delete", "icons::draw(1", "icons::draw(2"),
        ("header", "label, true", "label, false"),
        ("bitmap", "id, 24", "id, 32"),
        ("absent mask", "!bits.is_null()", "true"),
        ("text", "draw_text(cmd, clip", "draw_text(cmd, c.rect"),
        ("absent text", "return;", "icons::draw(1, c.rect, clip, c.paint); return;"),
        ("library back", "STR_HOME", "STR_BACK"),
        ("library toggle", "STR_TOGGLE", "{ let _ = STR_TOGGLE; STR_OPEN }"),
        ("library select", "STR_SELECT", "STR_OPEN"),
        ("library open", "_ => STR_OPEN", "_ => STR_SELECT"),
        ("library search", "STR_SEARCH", "{ let _ = STR_SEARCH; STR_DIR_UP }"),
        ("library down", "STR_DIR_DOWN", "STR_DIR_UP"),
        ("library physical", "window.text(h)", "window.text(1)"),
    ]:
        target = library if name.startswith("library ") else files
        assert target.count(before) == 1, name
        wrong = target.replace(before, after)
        result = run(files, wrong) if target is library else run(wrong, library)
        assert result != EXPECTED, name
        print("caught", name)


POPUP = r"""
#include <cstdio>
#include <initializer_list>
struct OptionPopup {
  int shown = 0;
  template<class Callback>
  void show(const char* title, const char* subject, const char* const* labels,
            int count, int first, Callback callback) {
    ++shown;
    printf("[%s] %s %d %s %d ", title, subject, count, labels[count-1], first);
    callback(count-1);
  }
};
// SHOW
int main() {
  const char* labels[] = {"open","delete","rename","extra"};
  for (int count : {1,2,3,4}) {
    OptionPopup popup;
    int choice = -1;
    xp_browser_popup_show(&popup, "book", labels, count, &choice);
    printf("%d %d\n", popup.shown, choice);
  }
}
"""


def popup(work):
    show = definition(FILES.read_text(), 'extern "C" void xp_browser_popup_show(')
    # FilesPhysical.cpp:36–40, at both bounds and just outside them.
    expected = ["0 -1", "[] book 2 delete 0 1 1", "[] book 3 rename 0 1 2", "0 -1"]
    for before, after in [(None, None), ("count < 2", "count < 1"),
                          ("count > 3", "count > 4"), ("*selected = i", "*selected = 0")]:
        body = show if before is None else show.replace(before, after)
        binary = work / "popup"
        subprocess.run([os.getenv("CXX", "c++"), "-std=c++20", "-x", "c++", "-", "-o", binary],
                       input=POPUP.replace("// SHOW", body), text=True, check=True)
        actual = subprocess.check_output([binary], text=True).splitlines()
        assert (actual == expected) == (before is None), actual
        print("popup", before or "matched", actual)


def verify(work):
    preview(work)
    popup(work)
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
