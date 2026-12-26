"""Routed BLE regression: J5D mapped buttons and Rust list routing.

The frozen baseline methods come from bcdfb338. Hardware edges and radio side
effects are test doubles; long-press consumption uses MappedInputManager code.
"""
from pathlib import Path
import subprocess
import sys
import tempfile

ROOT = Path(__file__).resolve().parents[2]
HERE = Path(__file__).resolve().parent


def method(source, signature):
    start = source.index(signature)
    end = source.index("{", start) + 1
    depth = 1
    while depth:
        depth += (source[end] == "{") - (source[end] == "}")
        end += 1
    return source[start:end]


def source(path):
    return (ROOT / path).read_text()


def run(archive, baseline=False, mutate=False):
    harness = (HERE / "ble_bridge.cpp").read_text()
    mapped = source("test/runtime_input/parent/MappedInputManager.cpp")
    code = "\n".join(method(mapped, s) for s in [
        "bool MappedInputManager::wasLongPressed(",
        "bool MappedInputManager::longPressReady(",
        "bool MappedInputManager::finishLongPress(",
        "void MappedInputManager::suppressNextRelease(",
        "bool MappedInputManager::consumeSuppressedRelease("])
    if baseline:
        code += (HERE / "ble_bridge_original.inc").read_text()
    if mutate:
        code = code.replace("view == View::Mapping && ", "")
    harness = harness.replace("// METHODS", code)
    with tempfile.TemporaryDirectory() as directory:
        cpp = Path(directory) / "bridge.cpp"
        binary = Path(directory) / "bridge"
        cpp.write_text(harness)
        subprocess.run(["c++", "-std=c++20", "-DXP_SD_FONT_CATALOG", "-DXP_APP_TEST", "-I", str(ROOT / "test/ui_runtime"),
                        "-I", str(ROOT / "test/reader_lifecycle"), "-I", str(ROOT / "test/sdfont_legacy/abi"),
                        "-I", str(ROOT / "test/font_cache/legacy"), "-DBASELINE=" + str(int(baseline)),
                        "-I", str(ROOT / "rust/crates/xp-ffi/include"), str(cpp),
                        str(ROOT / "test/cmake/xp_ffi_host.cpp"), archive, "-o", str(binary)], check=True)
        return subprocess.check_output([str(binary)], text=True)


if __name__ == "__main__":
    baseline = run(sys.argv[1], True)
    expected = (HERE / "ble_bridge.golden").read_text()
    assert baseline == expected, (baseline, expected)
    assert run(sys.argv[1], True, True) != expected
    candidate = run(sys.argv[1])
    assert candidate == expected, (candidate, expected)
    print("BLE bridge: original and candidate agree on all routed transitions")
