"""Exercise the first paint, the replay, the sleep copy and the restore of Home in home/bands.rs.

The file is the shipping text. The list frame, its leaves and the artwork are stand-ins. The frame has
its own tests in p33. With --faults, also check that seeded defects in the shipping text fail.
"""
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path
import subprocess
import sys
from tempfile import TemporaryDirectory

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[2]
sys.path.insert(0, str(HERE.parent))
from kept.check import replace_once  # noqa: E402

BANDS = ROOT / "rust/crates/xp-ffi/src/app/home/bands.rs"
MODULES = "mod art;\nmod navigation;\npub(super) use navigation::handoff;\n"
FAULTS = (
    ("another replay is current", "source.replay as usize != xp_home_replay as *const () as usize", "false"),
    ("a refused restore drops the popups", "            receipt.write(shown);\n", ""),
    ("the restore shows the popups", "shown.without_popups()", "shown"),
    ("a copy keeps the masks of the visit", "        home.release_masks();\n", ""),
    ("a failed sleep copy has no other plan", "if repeat && !out.is_null() && copy(home, memo, out) {\n        return true;\n    }",
     "if repeat && !out.is_null() {\n        return copy(home, memo, out);\n    }"),
    ("a copy without a repeat can repeat", "if repeat && !out.is_null() && copy(", "if !out.is_null() && copy("),
    ("a missing glyph keeps the title", "            cut.write(Command::default());\n", ""),
    ("the title has no font table", "        (*cut).generation = fonts.epoch();\n", ""),
    ("a replay cuts the title again", "        cut: ptr::null_mut(),\n    };", "        cut: ptr::dangling_mut(),\n    };"),
    ("the next update shows the old clock", "        memo: Memo::default(),", "        memo: ptr::read(ptr::addr_of!((*slot).memo)),"),
    ("popups cannot open above Home", "popups: true,", "popups: false,"),
)


def run(library, work, fault=None):
    text = replace_once(BANDS.read_text(), MODULES, "use crate::art;\n")
    # The host has 64-bit pointers.
    text = replace_once(text, "size_of::<[Command; 2]>()", "size_of::<[u64; 10]>()")
    text = replace_once(text, "align_of::<Command>()", "align_of::<u64>()")
    if fault:
        text = replace_once(text, *fault)
    # Use the actual post-paint writes, including the fitted-title mask.
    app = BANDS.parent.parent
    fit = next(line for line in (app / "home_text.rs").read_text().splitlines() if "|= 1 << book;" in line)
    home = (app / "home.rs").read_text()
    save = home.split("let clear = &mut frame.commands[0];", 1)[1].split("}", 1)[0]
    (work / "save.rs").write_text(f"{{ for book in 0..books {{ {fit} }} let cut = key; {save} }}")
    scene = ROOT / "rust/crates/crust-app/src/scene.rs"
    text = replace_once(text, "use crust_app::scene::with_scene;", f'#[path = "{scene}"] mod draw; use draw::with_scene;')
    (work / "bands.rs").write_text(text)
    rustc = ["rustc", "--edition=2021", "-Awarnings", "-Copt-level=0"]
    (work / "probe.rs").write_text((HERE / "probe.rs").read_text().replace("/bands.rs", str(work / "bands.rs")))
    subprocess.run([*rustc, work / "probe.rs", "--extern", f"xp_ui={library}", "-o", work / "probe"],
                   check=True, cwd=ROOT / "rust")
    return subprocess.run([work / "probe"], timeout=20, capture_output=bool(fault)).returncode


def detects(library, directory, index):
    name, *fault = FAULTS[index]
    work = Path(directory) / str(index)
    work.mkdir()
    return None if run(library, work, fault) else name


if __name__ == "__main__":
    with TemporaryDirectory() as directory:
        work = Path(directory)
        library = work / "libxp_ui.rlib"
        (work / "ui.rs").write_text(f'#[path = "{ROOT / "rust/crates/xp-ui/src/scene.rs"}"]\npub mod scene;\n')
        subprocess.run(["rustc", "--edition=2021", "-Awarnings", "--crate-type=rlib", "--crate-name=xp_ui", work / "ui.rs",
                        "-o", library], check=True, cwd=ROOT / "rust")
        if run(library, work):
            raise SystemExit("Home failed")
        faults = range(len(FAULTS)) if "--faults" in sys.argv else ()
        with ThreadPoolExecutor(4) as pool:
            missed = [name for name in pool.map(lambda index: detects(library, directory, index), faults) if name]
        if missed:
            raise SystemExit(f"Undetected: {missed}")
