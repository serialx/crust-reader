"""Compare both snapshot producers with J5D, including their ordered, lazy GPIO reads."""
from pathlib import Path
import subprocess
import tempfile
import shutil
import sys

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[1]
PARENT = HERE / "parent"
sys.path.insert(0, str(ROOT / "test"))
from rust_host import cxx_command, rustc_cxx_link_args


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
    command = [*cxx_command(), "-O2", "-std=c++20", "-DFREEINK_CAP_TOUCH=1", "-DENABLE_SERIAL_CONTROL",
                    "-DCROSSPOINT_SERIAL_TEST_HOOKS", "-I" + str(out), "-I" + str(folder),
                    "-I" + str(PARENT), "-I" + str(ROOT / "src"), "-I" + str(ROOT / "rust/crates/xp-ffi/include"),
                    *extra]
    if folder == PARENT:
        subprocess.run([*command, str(HERE / "mapping.cpp"), "-o", str(exe)], check=True)
    else:
        driver = (HERE / "mapping.cpp").read_text().replace("mapped.pollFinish();", "finish();")
        (out / "driver.cpp").write_text(driver.rstrip()[:-1] + """
  return 0;
}
extern "C" void compare(Sample read, bool (*release)(), void (*end)(), Reader query) {
  sample = read;
  reader_probe = query;
  consume = release;
  finish = end;
  mapping_cases();
}
""")
        subprocess.run([*command, "-c", str(out / "driver.cpp"), "-o", str(out / "driver.o")], check=True)
        shutil.copy(HERE / "compare.rs", out)
        shutil.copy(ROOT / "rust/crates/xp-ffi/src/app/buttons.rs", out)
        model = ROOT / "rust/crates/xp-ui/src/model.rs"
        (out / "model.rs").write_text(part(model, "#[repr(C)]", "pub const CONFIRM"))
        obj = out / "driver.o"
        if sys.platform == "darwin":
            links = ["-C", f"link-arg={obj}", "-l", "c++"]
        else:
            links = rustc_cxx_link_args(obj)
        subprocess.run(["rustc", "--edition=2021", "--cfg", 'feature="serial-control"', "-O",
                        str(out / "compare.rs"), *links, "-o", str(exe)], check=True)
    return subprocess.check_output([exe]).splitlines()


def reference(folder, snapshot, driver):
    code = snapshot.read_text()
    return methods(folder) + "\n" + code[code.index("template <bool ExplicitHome"):] + "\n" + driver


with tempfile.TemporaryDirectory() as tmp:
    out = Path(tmp)
    frozen = reference(PARENT, PARENT / "RustInputSnapshot.h", (PARENT / "mapped.inc").read_text())
    # Use the J5D service's actual mask decoder, including its default refusal.
    frozen += """
static uint8_t reader_probe(uint32_t mask, uint8_t kind, uint8_t home) {
  B button;
""" + part(PARENT / "ReaderUtils.h", "switch (mask)", "switch (static_cast<XpUiReaderButtonQuery>") + """
  if (kind == 0) return mapped.wasPressed(button, static_cast<H>(home));
  if (kind == 1) return mapped.wasReleased(button, static_cast<H>(home));
  return mapped.wasLongPressed(button, 1000, static_cast<H>(home));
}
"""
    expected = run(out, PARENT, frozen)
    source = ROOT / "src/MappedInputManager.cpp"
    code = methods(PARENT)
    current = "\n".join([
        part(source, "bool MappedInputManager::isPowerHeld", "void MappedInputManager::pollFeedback"),
        part(source, "bool MappedInputManager::isNavDirectionSwapped", "namespace {"),
        part(source, "bool MappedInputManager::hasTouch", "void MappedInputManager::rememberTouch"),
        source.read_text()[source.read_text().index("bool MappedInputManager::wasHomeGesture()"):],
        code[code.index("inline freeink::ui::InputSnapshot touchSnapshotFrom"):],
        part(ROOT / "src/components/RustInputSnapshot.h", "inline void sampleInputTail", "// Read the current"),
        part(ROOT / "src/main.cpp", "void mappedSnapshot(", "uint8_t serviceConsole").replace(
            "void mappedSnapshot(", "void nativeSnapshot("),
        (HERE / "current.inc").read_text(),
    ])
    actual = run(out, ROOT / "src", current)
    if actual != expected:
        raise AssertionError(next((i, a, b) for i, (a, b) in enumerate(zip(actual, expected)) if a != b))
    for old, new in [("heldMs < thresholdMs", "heldMs <= thresholdMs"),
                     ("gpio.wasPressed(HalGPIO::BTN_BACK)", "gpio.wasPressed(HalGPIO::BTN_LEFT)"),
                     ("remoteInput.reset();", ""), ("released |= bit;", "released = bit;")]:
        assert old in frozen
        assert run(out, PARENT, frozen.replace(old, new)) != expected, old
    print(len(expected), "matching traces, four faults rejected")
