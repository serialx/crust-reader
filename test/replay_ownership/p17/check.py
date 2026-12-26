"""Draw, replay and copy the XTC chapter list with doubles for the list kit and the panel.

Every case checks the order of the calls, the saved title lengths, both hit banks, and that all
blocks are freed. Then seeded defects in the shipping text must fail.
"""
from pathlib import Path
import re
import subprocess
from tempfile import TemporaryDirectory

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[2]
CRATES = ROOT / "rust/crates"
UI = CRATES / "xp-ui/src"
APP = CRATES / "xp-ffi/src/app"
CHAPTERS = APP / "epub/xtc/chapters"
FAULTS = (
    ("hits published after the refresh", "        self.publish();\n        (app.resources.refresh)(Refresh::Fast as u8);",
     "        (app.resources.refresh)(Refresh::Fast as u8);\n        self.publish();"),
    ("receipt in the live hit bank", "frame.hits[bank ^ 1]", "frame.hits[bank]"),
    ("unfinished transfer not published", "xp_native_source_publish(shown.cast());",
     "if done.complete { xp_native_source_publish(shown.cast()); }"),
    ("lengths of a partial picture", "measured && !done.receipt.partial()", "measured"),
    ("lengths without file metrics", "labels.cuts.is_some() && !labels.metrics()", "false"),
    ("lengths of an unnamed row", "|id| self.named(id)", "|_| true"),
    ("cuts of a hidden picture", "!shown.is_null() && xp_native_simple_current(shown.cast())", "!shown.is_null()"),
    ("old picture kept by a draw", "scene::shown_list::withdraw(shown);", ""),
    ("replay of a hidden picture", " || !xp_native_simple_current(slot)", ""),
    ("rows and a visitor together", " || visit.is_some() != out.is_null()", ""),
    ("refused memory answered with frozen rows", "copied.then_some(captured)", "Some(captured)"),
    ("failed copy refused", "Some(false) => {}", "Some(false) => return false,"),
    ("refused title drawn whole", "Err(_) => return false,", "Err(_) => text,"),
)


def library(work):
    (work / "scene.rs").write_text(re.sub(r"^//!.*\n", "", (UI / "scene.rs").read_text(), flags=re.M))
    root = (UI / "network/wifi_resources/mod.rs").read_text()
    # The rows of the Wi-Fi list need more of xp-ui, and this test does not use them.
    root = re.sub(r"^//!.*\n|^#\[cfg\(test\)\]\nmod tests;\n|^(?:pub use|mod) row\b.*\n", "", root, flags=re.M)
    root = re.sub(r"^((?:pub )?mod (\w+);)$", lambda m: f'#[path = "{UI}/network/wifi_resources/{m[2]}.rs"]\n{m[1]}',
                  root, flags=re.M)
    (work / "resources.rs").write_text(root)
    # Use modules so that the shipping inner attributes stay in scope.
    (work / "xp_ui.rs").write_text((HERE / "xp_ui.rs").read_text())
    subprocess.run(["rustc", "--edition=2021", "-Awarnings", "--crate-type=rlib", "--crate-name=xp_ui",
                    work / "xp_ui.rs", "-o", work / "libxp_ui.rlib"], check=True, cwd=ROOT / "rust")


def run(work, replay):
    public = lambda text: re.sub(r"\bpub\((?:in [\w:]+|super|crate)\)", "pub", text)
    # The host pointers need eight-byte alignment. The firmware build checks the real bank.
    align = " && align_of::<Shown>() <= align_of::<Bank>()"
    if replay.count(align) != 1:
        raise SystemExit("rebind the bank assertion")
    (work / "replay.rs").write_text(public(replay.replace(align, "")))
    (work / "cuts.rs").write_text(public((CHAPTERS / "cuts.rs").read_text()))
    cutter = public((APP / "row_presenter/chapter_cuts.rs").read_text())
    (work / "chapter_cuts.rs").write_text(cutter.replace("#[cfg(test)]\nmod tests;\n", ""))
    (work / "chapters.rs").write_text((HERE / "chapters.rs").read_text())
    world = (HERE / "world.rs").read_text()
    for name in ("chapter_cuts.rs", "../../chapters.rs"):
        world = world.replace(f'#[path = "{name}"]', f'#[path = "{work / Path(name).name}"]')
    (work / "world.rs").write_text(world)
    exe = work / "picker"
    built = subprocess.run(["rustc", "--edition=2021", "-Awarnings", "-Cdebug-assertions=on", "-Cpanic=abort",
                            "--extern", f"xp_ui={work / 'libxp_ui.rlib'}", work / "world.rs", "-o", exe],
                           cwd=ROOT / "rust", capture_output=True, text=True)
    if built.returncode:
        raise SystemExit(built.stderr)
    return subprocess.run([exe], capture_output=True, text=True, timeout=30)


if __name__ == "__main__":
    text = (CHAPTERS / "replay.rs").read_text()
    with TemporaryDirectory() as directory:
        work = Path(directory).resolve()
        library(work)
        result = run(work, text)
        if result.returncode:
            raise SystemExit(result.stdout + result.stderr)
        for name, old, new in FAULTS:
            if text.count(old) != 1:
                raise SystemExit(f"{name}: rebind the fault")
            if not run(work, text.replace(old, new)).returncode:
                raise SystemExit(f"accepted {name}")
            print("Rejected", name)
        print(result.stdout, end="")
