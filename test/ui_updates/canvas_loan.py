"""Run the firmware replay guard against the C++ command bank and a stalled worker."""
from pathlib import Path
import subprocess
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
    methods = [definition(header, "struct UpdateCanvas {") + ";"]
    for signature in (
        "UpdateCanvas::UpdateCanvas(", "UpdateCanvas::~UpdateCanvas(",
        "UpdateCanvas::ResourceLock::ResourceLock(", "UpdateCanvas::ResourceLock::~ResourceLock(",
        "bool UpdateCanvas::reserve(", "void UpdateCanvas::forget(", "void UpdateCanvas::prepareText(",
        "void UpdateCanvas::releaseText(", "const char* UpdateCanvas::text(",
        "const char* UpdateCanvas::dynamicText(", "bool UpdateCanvas::row(",
        "void UpdateCanvas::setFamilyStatus(",
    ):
        methods.append(definition(canvas, signature))
    for signature in (
        "void xp_update_lock(", "void xp_update_unlock(", "void xp_update_unlend(",
        "bool xp_update_reserve(", "void* xp_update_loan(", "void xp_update_detach(",
    ):
        methods.append('extern "C" ' + definition(canvas, signature))
    (work / "canvas.inc").write_text("\n".join(methods))

    updates = ROOT / "rust/crates/xp-ffi/src/app/updates"
    guard = definition((updates / "mod.rs").read_text(), "impl Drop for Lock")
    replay = definition((updates / "replay.rs").read_text(), 'unsafe extern "C" fn xp_update_replay(')
    (work / "probe.rs").write_text((HERE / "loan.rs").read_text() + guard + "\n#[no_mangle]\n" + replay)


def run(work, deps):
    stage(work)
    lib = work / "loan.a"
    exe = work / "loan"
    subprocess.run(["rustc", "--edition=2021", "--crate-type=staticlib", "-Cpanic=abort", "-Clto=thin", "-Copt-level=1",
                    "-Ldependency=" + str(deps), "--extern", "xp_ui=" + str(next(deps.glob("libxp_ui-*.rlib"))),
                    work / "probe.rs", "-o", lib], cwd=ROOT / "rust", check=True)
    subprocess.run(["c++", "-std=c++20", "-pthread", "-UNDEBUG", "-I", work,
                    "-I", ROOT / "rust/crates/xp-ffi/include", HERE / "CanvasLoan.cpp", lib, "-o", exe], check=True)
    subprocess.run([exe], check=True, timeout=10)


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as folder:
        run(Path(folder), Path(sys.argv[1]).resolve().parent / "deps")
