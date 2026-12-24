"""Run the firmware keyboard callbacks with a native detached owner and list double."""
import os
from pathlib import Path
import subprocess
import sys
from tempfile import TemporaryDirectory

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[2]
sys.path.insert(0, str(HERE.parent))
from list_source import list_source
APP = ROOT / "rust/crates/xp-ffi/src/app"


def run(work):
    header = list_source()
    (work / "list.rs").write_text(header[header.index("type Raw"):header.index("    fn freeink_x3")] + "}\n")
    replay = (APP / "keyboard/replay.rs").read_text()
    # The device checks sizes on RV32. Supply the activity and image builder
    # here, retaining the real capture, visitor, operations and release code.
    (work / "replay.rs").write_text(replay[replay.index("type Raw"):replay.index("const _: ()")] +
                                   replay[replay.index("static KEYBOARD:"):replay.index("struct Painter")])
    simple = (ROOT / "src/components/SimpleScreenPresentation.cpp").read_text()
    (work / "freeze.inc").write_text(simple[simple.index("struct KeyboardPixels"):simple.index("static_assert(sizeof(KeyboardBinding)")] +
                                    simple[simple.index("void freezeKeyboard("):simple.index("#endif", simple.index("void freezeKeyboard("))])
    lib = work / "probe.a"
    env = dict(os.environ, OUT_DIR=str(work))
    subprocess.run(["rustc", "--edition=2021", "--crate-type=staticlib", "-C", "panic=abort",
                    HERE / "probe.rs", "-o", lib], cwd=ROOT / "rust", check=True, env=env)
    exe = work / "probe"
    subprocess.run([os.environ.get("CXX", "c++"), "-std=c++20", "-DFREEINK_DEVICE_X3=1",
                    "-I", ROOT / "lib/GfxRenderer", "-I", ROOT / "rust/crates/xp-ffi/include",
                    "-I", work, HERE / "Keyboard.cpp", lib, "-ldl", "-pthread", "-o", exe], check=True)
    subprocess.run([exe], check=True, timeout=10)


if __name__ == "__main__":
    with TemporaryDirectory() as directory:
        run(Path(directory))
