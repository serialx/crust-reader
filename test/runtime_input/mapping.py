"""Compare both snapshot producers with J5D, including their ordered, lazy GPIO reads."""
from pathlib import Path
import subprocess
import tempfile

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[1]
PARENT = HERE / "parent"


def part(path, start, end):
    text = path.read_text()
    i = text.index(start)
    return text[i:text.index(end, i)]


def methods(folder):
    source = folder / "MappedInputManager.cpp"
    return "\n".join([
        part(source, "bool MappedInputManager::isPowerHeld", "void MappedInputManager::update"),
        part(source, "XpHalInputPoll MappedInputManager::pollRaw", "void MappedInputManager::pollFeedback"),
        part(source, "void MappedInputManager::pollFinish", "HomeButtonAction MappedInputManager::homeButtonAction"),
        part(source, "bool MappedInputManager::isNavDirectionSwapped", "namespace {"),
        part(source, "bool MappedInputManager::hasTouch", "void MappedInputManager::rememberTouch"),
        source.read_text()[source.read_text().index("bool MappedInputManager::wasHomeGesture()"):],
        part(ROOT / "src/components/UiAppHelpers.h", "inline freeink::ui::InputSnapshot touchSnapshotFrom", "\n}") + "\n}",
        (PARENT / "ButtonNavigator.cpp").read_text(),
    ])


def run(out, folder, code, extra=()):
    (out / "methods.inc").write_text(code)
    (out / "ButtonNavigator.h").write_text((PARENT / "ButtonNavigator.h").read_text())
    (out / "HalGPIO.h").write_text((HERE / "mapping_gpio.h").read_text())
    exe = out / "mapping"
    subprocess.run(["c++", "-O2", "-std=c++20", "-DFREEINK_CAP_TOUCH=1", "-DENABLE_SERIAL_CONTROL",
                    "-DCROSSPOINT_SERIAL_TEST_HOOKS", "-I" + str(out), "-I" + str(folder),
                    "-I" + str(PARENT), "-I" + str(ROOT / "src"), "-I" + str(ROOT / "rust/crates/xp-ffi/include"),
                    str(HERE / "mapping.cpp"), *extra, "-o", str(exe)], check=True)
    return subprocess.check_output([exe]).splitlines()


def reference(folder, snapshot, driver):
    code = snapshot.read_text()
    return methods(folder) + "\n" + code[code.index("template <bool ExplicitHome"):] + "\n" + driver


with tempfile.TemporaryDirectory() as tmp:
    out = Path(tmp)
    frozen = reference(PARENT, PARENT / "RustInputSnapshot.h", (PARENT / "mapped.inc").read_text())
    expected = run(out, PARENT, frozen)
    current = reference(ROOT / "src", ROOT / "src/components/RustInputSnapshot.h",
                        part(ROOT / "src/main.cpp", "void mappedSnapshot(", "uint8_t serviceConsole"))
    assert expected == run(out, ROOT / "src", current)
    for old, new in [("heldMs < thresholdMs", "heldMs <= thresholdMs"),
                     ("gpio.wasPressed(HalGPIO::BTN_BACK)", "gpio.wasPressed(HalGPIO::BTN_LEFT)"),
                     ("remoteInput.reset();", ""), ("released |= bit;", "released = bit;")]:
        assert old in frozen
        assert run(out, PARENT, frozen.replace(old, new)) != expected, old
    print(len(expected), "matching traces, four faults rejected")
