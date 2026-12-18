"""Drive the production Bluetooth child and runtime against a scripted radio."""
from pathlib import Path
import subprocess
import tempfile
import sys
from rust_host import generated_i18n_directory

ROOT = Path(__file__).resolve().parents[1]


def run(root, archive):
    activity = root / "src/activities/settings"
    radio = root / "lib/BlePageTurner"
    source = (activity / "BleSettingsActivity.cpp").read_text()
    header = (activity / "BleSettingsActivity.h").read_text()
    header = header[header.index("class BleSettingsActivity"):].replace(" private:", " public:")
    source = source[source.index("namespace {"):]
    rows = (activity / "SettingsUiActivity.h").read_text()
    rows = rows[rows.index("struct SettingsUiRow"):rows.index("class SettingsUiActivity")]
    harness = (ROOT / "test/ui_settings/ble_radio.cpp").read_text()
    with tempfile.TemporaryDirectory() as directory:
        out = Path(directory)
        (out / "child.inc").write_text(rows + header + source)
        (out / "radio.cpp").write_text(harness)
        exe = out / "radio"
        includes = [root / "test/sdfont_legacy/abi", root / "test/font_cache/legacy", root / "test/reader_lifecycle",
                    generated_i18n_directory(archive), radio / "include", radio / "src", root / "freeink-sdk/libs/network/BleKeyboardHost/include",
                    root / "rust/crates/xp-ffi/include"]
        subprocess.run(["c++", "-std=c++20", "-DXP_SD_FONT_CATALOG", "-DXP_APP_TEST",
                        *["-I" + str(p) for p in includes], out / "radio.cpp", radio / "src/Runtime.cpp",
                        root / "test/cmake/xp_ffi_host.cpp", archive, "-o", exe], check=True)
        return subprocess.check_output([exe], text=True)


if __name__ == "__main__":
    trace = run(ROOT, sys.argv[1])
    expected = (ROOT / "test/ui_settings/ble_radio.golden").read_text()
    assert trace == expected, trace
    print("Bluetooth input, radio, save, repaint and teardown match the recorded sequence")
