"""Draw, replay, copy and rebuild the lists of the reader, Files and Library with doubles for the
list kit and the panel.

Every case checks the leaves, the order of the calls, the saved line cuts, and that all blocks are
freed. Then seeded defects in the shipping text must fail.
"""
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path
import re
import subprocess
from tempfile import TemporaryDirectory

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[2]
CRATES = ROOT / "rust/crates"
UI = CRATES / "xp-ui/src"
APP = CRATES / "xp-ffi/src/app"
FAULTS = (
    ("incomplete picture published", "if shown.complete {", "if true {"),
    ("header of another update", "status: self.status,\n            kind,", "status: None,\n            kind,"),
    ("rows and a visitor together", " || visit.is_some() != out.is_null()", ""),
    ("copy of a covered list", "current_source() != self.record.cast()", "current_source().is_null()"),
    ("refused copy without frozen rows", "(self.repeat && self.copy(commands, labels)) || self.visit(commands, labels)",
     "if self.repeat { self.copy(commands, labels) } else { self.visit(commands, labels) }"),
    ("popups of the panel stay", "popups: true,", "popups: false,"),
    ("lengths of a partial picture", "if installed.partial() {", "if false {"),
    ("lengths without file metrics", " && !recording.metrics()", " && false"),
    ("refused title drawn whole", "Err(_) => Some(false),", "Err(_) => None,"),
    ("saved cuts not used", "    recording.lines = Lines::Rows(&cuts);\n", ""),
    ("controls published by a replay", "            sample,\n            first: false,", "            sample,\n            first: true,"),
    ("copy borrows the header scratch", "        leaves::Source::LibrarySleep,\n    )\n}",
     "        leaves::Source::Library(&mut library::HeaderHits {published: 0, scratch: [0; 16]}, false),\n    )\n}"),
    ("long folder header drawn", "HEADER_FOLDER if self.flag =>", "HEADER_FOLDER if false =>"),
    ("empty bookmarks can be opened", "&& self.flag;\n", "&& false;\n"),
    ("percent words measured in one style", "labels.overlay && file_metrics(fonts)", "false"),
    ("bookmarks on the standard underlay", "Underlay::Bookmarks\n", "Underlay::Standard\n"),
    ("window of the end page", "Window::None\n", "Window::ReaderMenu\n"),
    ("rebuild without the header status", "Recording::repeat(labels, self.status)", "Recording::repeat(labels, None)"),
)


def library(work):
    strip = lambda text: re.sub(r"^//!.*\n", "", text, flags=re.M)
    (work / "scene.rs").write_text(strip((UI / "scene.rs").read_text()))
    root = (UI / "network/wifi_resources/mod.rs").read_text()
    # The rows of the Wi-Fi list need more of xp-ui, and this test does not use them.
    root = re.sub(r"^//!.*\n|^#\[cfg\(test\)\]\nmod tests;\n|^(?:pub use|mod) row\b.*\n", "", root, flags=re.M)
    root = re.sub(r"^((?:pub )?mod (\w+);)$", lambda m: f'#[path = "{UI}/network/wifi_resources/{m[2]}.rs"]\n{m[1]}',
                  root, flags=re.M)
    (work / "resources.rs").write_text(root)
    # The handles of each view.
    def handles(path):
        return "".join(re.findall(r"^pub const \w+: u32 = (?:crate::scene::)?\w+;\n", (UI / path).read_text(), flags=re.M))
    screens = (UI / "reader_chrome/list.rs").read_text()
    screen = screens[screens.index("#[repr(u8)]\n#[derive(Clone, Copy, PartialEq, Eq)]\npub enum Screen"):]
    screen = screen[:screen.index("}") + 1]
    (work / "handles.rs").write_text(
        f"pub mod home {{ pub mod file_view {{ {handles('home/file_view.rs')} }}\n"
        f"pub mod library_view {{ {handles('home/library_view.rs')} }} }}\n"
        f"pub mod reader_chrome {{ pub mod list {{ {handles('reader_chrome/list.rs')} {screen} }} }}\n"
        f"pub mod utility {{ {handles('utility/view.rs')} }}\n")
    # Use modules so that the shipping inner attributes stay in scope.
    (work / "xp_ui.rs").write_text((HERE / "xp_ui.rs").read_text())
    subprocess.run(["rustc", "--edition=2021", "-Awarnings", "--crate-type=rlib", "--crate-name=xp_ui",
                    work / "xp_ui.rs", "-o", work / "libxp_ui.rlib"], check=True, cwd=ROOT / "rust")


def run(work, name, displayed, compare=False):
    out = work / name
    out.mkdir()
    public = lambda text: re.sub(r"\bpub\((?:in [\w:]+|super|crate)\)", "pub", text)
    # The firmware build checks the size of the record. Host pointers are wider.
    displayed, count = re.subn(r"const _: \(\) = \{\n    assert!\(size_of::<Record>.*?\n\};\n", "", displayed, flags=re.S)
    if count != 1:
        raise SystemExit("rebind the record assertion")
    (out / "displayed.rs").write_text(public(displayed))
    for cuts in ("cuts.rs", "chapter_cuts.rs"):
        text = (APP / "row_presenter" / cuts).read_text().replace("#[cfg(test)]\nmod tests;\n", "")
        text = text.replace('#[cfg(any(test, all(feature = "display-uc8253", target_os = "none")))]\n', "")
        (out / cuts).write_text(public(re.sub(r"^//!.*\n", "", text, flags=re.M)))
    for source in ("world.rs", "cases.rs"):
        text = (HERE / source).read_text()
        (out / source).write_text(re.sub(r'#\[path = "(\w+\.rs)"\]', lambda m: f'#[path = "{out / m[1]}"]', text))
    exe = out / "lists"
    built = subprocess.run(["rustc", "--edition=2021", "-Awarnings", "-Cdebug-assertions=on", "-Cpanic=abort",
                            *(["--cfg", 'feature="simple-band-compare"'] if compare else []),
                            "--extern", f"xp_ui={work / 'libxp_ui.rlib'}", out / "world.rs", "-o", exe],
                           cwd=ROOT / "rust", capture_output=True, text=True)
    if built.returncode:
        raise SystemExit(name + "\n" + built.stderr)
    return subprocess.run([exe], capture_output=True, text=True, timeout=30)


def main():
    text = (APP / "epub/children/displayed.rs").read_text()
    # The menu measures the font that the device draws it with.
    body = re.search(r"^const BODY_FONT: i32 = (-?\d+);", text, flags=re.M)[1]
    ids = (ROOT / "lib/EpdFont/BuiltinFontIds.h").read_text()
    if not re.search(rf"\bUI_10_FONT_ID\b[ =(]*{re.escape(body)}\b", ids):
        raise SystemExit("BODY_FONT is not UI_10_FONT_ID")
    with TemporaryDirectory() as directory:
        work = Path(directory).resolve()
        library(work)
        # The records of Files and Library also exist in the simple-band-compare profile.
        for name, compare in (("release", False), ("compare", True)):
            result = run(work, name, text, compare)
            if result.returncode:
                raise SystemExit(result.stdout + result.stderr)
        for name, old, new in FAULTS:
            if text.count(old) != 1:
                raise SystemExit(f"{name}: rebind the fault")
        with ThreadPoolExecutor(3) as pool:
            seeded = pool.map(lambda f: run(work, f[0].replace(" ", "-"), text.replace(*f[1:])), FAULTS)
            for (name, _, _), done in zip(FAULTS, seeded):
                if not done.returncode:
                    raise SystemExit(f"accepted {name}")
                print("Rejected", name)
        print(result.stdout, end="")


if __name__ == "__main__":
    main()
