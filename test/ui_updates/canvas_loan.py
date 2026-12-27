"""Run the firmware replay guard against the C++ command bank and a stalled worker."""

from pathlib import Path
import os
import subprocess
from canvas_owner import owner
import sys
import tempfile

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[1]
sys.path.insert(0, str(ROOT / "test/reader_lifecycle"))
from extract import definition


def stage(work):
    native = ROOT / "src/activities/settings"
    canvas = (native / "UpdateCanvas.cpp").read_text()
    header = (native / "UpdateCanvas.h").read_text()
    methods = [definition(header, "struct UpdateCanvas {") + ";", "UpdateCanvas::~UpdateCanvas() = default;"]
    for signature in (
        "UpdateCanvas::UpdateCanvas(",
        "bool UpdateCanvas::reserve(",
        "void UpdateCanvas::forget(",
    ):
        methods.append(definition(canvas, signature))
    for signature in (
        "void xp_update_lock(",
        "void xp_update_unlock(",
        "bool xp_update_reserve(",
        "void* xp_update_loan(",
        "void xp_update_detach(",
    ):
        methods.append('extern "C" ' + definition(canvas, signature))
    (work / "canvas.inc").write_text("\n".join(methods))

    updates = ROOT / "rust/crates/xp-ffi/src/app/updates"
    guard = definition((updates / "mod.rs").read_text(), "impl Drop for Lock")
    replay = definition((updates / "replay.rs").read_text(), 'unsafe extern "C" fn xp_update_replay(')
    status = definition((updates / "fonts.rs").read_text(), "fn status(")
    lock = definition((updates / "mod.rs").read_text(), "fn lock(")
    (work / "probe.rs").write_text(
        owner()
        + (HERE / "loan.rs").read_text()
        + guard
        + "impl Screen {"
        + lock
        + status
        + "}\n#[no_mangle]\n"
        + replay
    )


def run(work, deps):
    stage(work)
    lib = work / "loan.a"
    exe = work / "loan"
    subprocess.run(
        [
            "rustc",
            "--edition=2021",
            "--crate-type=staticlib",
            "-Cpanic=abort",
            "-Clto=thin",
            "-Copt-level=1",
            "-Ldependency=" + str(deps),
            "--extern",
            "xp_ui=" + str(next(deps.glob("libxp_ui-*.rlib"))),
            work / "probe.rs",
            "-o",
            lib,
        ],
        cwd=ROOT / "rust",
        env=dict(os.environ, RUSTC_BOOTSTRAP="1"),
        check=True,
    )
    subprocess.run(
        [
            "c++",
            "-std=c++20",
            "-pthread",
            "-UNDEBUG",
            "-I",
            work,
            "-I",
            ROOT / "rust/crates/xp-ffi/include",
            HERE / "CanvasLoan.cpp",
            lib,
            "-o",
            exe,
        ],
        check=True,
    )
    subprocess.run([exe], check=True, timeout=10)


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as folder:
        run(Path(folder), Path(sys.argv[1]).resolve().parent / "deps")
