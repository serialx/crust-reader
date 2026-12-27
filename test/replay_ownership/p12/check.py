"""Run the update binding on the shown-list adapter, with fakes for the list frame and the canvas."""
import os
from pathlib import Path
import subprocess
import sys
from tempfile import TemporaryDirectory

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[2]
sys.path.insert(0, str(ROOT / "test/reader_lifecycle"))
from test_popup_resource import definition

APP = ROOT / "rust/crates/xp-ffi/src/app"


def build(work):
    for folder in ("app/scene", "app/updates"):  # The #[path] of a nested module starts there.
        (work / folder).mkdir(parents=True)
    (work / "checks.rs").write_text(definition((APP / "updates/mod.rs").read_text(), "impl Drop for Lock"))
    (work / "bar.rs").write_text(definition((APP / "updates/paint.rs").read_text(), "fn bar("))
    (work / "progress.rs").write_text((APP / "updates/progress.rs").read_text())
    for name, source in (("shown_list.rs", APP / "scene/shown_list.rs"), ("replay.rs", APP / "updates/replay.rs"),
                         ("scene.rs", ROOT / "rust/crates/xp-ui/src/scene.rs"), ("list.rs", HERE.parent / "shown_list_frame.rs"),
                         ("probe.rs", HERE / "probe.rs")):
        # The host has wide pointers.
        text = source.read_text()
        text = text.replace("mem::size_of::<Record>() == 72 && ", "")
        (work / name).write_text(text.replace("pub(super)", "pub(crate)") if name == "replay.rs" else text)
    binary = work / "probe"
    subprocess.run([os.environ.get("RUSTC", "rustc"), "--edition=2021", work / "probe.rs", "-o", binary],
                   check=True, cwd=ROOT / "rust")
    subprocess.run([binary], check=True, timeout=10)


if __name__ == "__main__":
    with TemporaryDirectory() as directory:
        build(Path(directory))
