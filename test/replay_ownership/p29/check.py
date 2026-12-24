"""Run the live toolbar update from install to baseline against a scripted panel.

Every case checks the order of the panel and page calls, and that all blocks are freed.
"""
import os
from pathlib import Path
import re
import subprocess
from tempfile import TemporaryDirectory

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[2]
LIVE = ROOT / "rust/crates/xp-ffi/src/app/epub/toolbar_bands/pending.rs"
FAULTS = (
    ("visitor without a reference", "(*update).references += 1;", ""),
    ("foreign baseline", "baseline.as_ref().release as usize == ours as usize", "true"),
    ("source kept after a drop", "leaves().source(ptr::null_mut());", ""),
    ("published before a complete upload", "bands as usize >= ", "bands as usize + 1 >= "),
    ("feed without a check", "first == g.first() && count == g.first_rows()", "true"),
    ("one answer for every panel", "complete || leaves().query(Query::DirectToolbar) == 0", "complete"),
    ("X4 window closed twice", "g.width != 800 || ", "true || "),
    ("page kept after a drop", "xp_epub_release_page(self.page);", ""),
)


def run(work, live):
    # The cases sit at the crate root, so open the module and drop its inner comments.
    text = re.sub(r"^//!.*\n", "", live, flags=re.M)
    (work / "pending.rs").write_text(re.sub(r"pub\((?:super|in crate::app::epub)\)", "pub(crate)", text))
    exe = work / "update"
    built = subprocess.run(["rustc", "--edition=2021", "-Awarnings", "-Cdebug-assertions=on", "-Cpanic=abort",
                            HERE / "world.rs", "-o", exe], cwd=ROOT / "rust", capture_output=True, text=True,
                           env={**os.environ, "PENDING": str(work / "pending.rs")})
    if built.returncode:
        raise SystemExit(built.stderr)
    return subprocess.run([exe], capture_output=True, text=True, timeout=30)


if __name__ == "__main__":
    text = LIVE.read_text()
    with TemporaryDirectory() as directory:
        work = Path(directory).resolve()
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
