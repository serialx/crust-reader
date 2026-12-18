"""Exercise the X3 floating interval's admission of a suspended settings list."""
import os
from pathlib import Path
import subprocess
import sys
from tempfile import TemporaryDirectory

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[1]
sys.path.insert(0, str(ROOT / "test/reader_lifecycle"))
from extract import definition


def main():
    adapter = (ROOT / "src/activities/RustActivityAdapter.cpp").read_text()
    chrome = (ROOT / "src/components/SimpleScreenPresentation.cpp").read_text()
    with TemporaryDirectory() as directory:
        work = Path(directory)
        (work / "capture.inc").write_text(
            definition(adapter, "bool RustActivityAdapter::captureDialogUnderlay("))
        (work / "dialog.inc").write_text(
            definition(chrome, "static bool captureParent(") + "\n" +
            definition(chrome, "static bool record(SimpleBands& bands, const XpUiScene& scene, "
                               "const DialogFrame&"))
        exe = work / "interval"
        subprocess.run([os.environ.get("CXX", "c++"), "-std=c++20", "-I", work,
                        HERE / "IntervalUnderlay.cpp", "-o", exe], check=True)
        subprocess.run([exe], check=True, timeout=10)


if __name__ == "__main__":
    main()
