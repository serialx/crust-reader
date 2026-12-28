"""Build the firmware drawing objects for the single-threaded X3 host."""
from pathlib import Path
import re
import shlex
import subprocess
import sys

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[2]
NATIVE = HERE / "native"
SOURCES = """
src/components/themes/BaseTheme.cpp
src/CrossPointSettings.cpp
freeink-sdk/libs/display/FreeInkDisplay/src/FreeInkDisplay.cpp
freeink-sdk/libs/ui/FreeInkUI/src/FreeInkUI.cpp
lib/GfxRenderer/GfxRenderer.cpp
lib/hal/HalDisplay.cpp
src/components/ListLeaves.cpp
src/MappedInputManager.cpp
src/components/MenuPresentation.cpp
lib/GfxRenderer/PreparedScreenText.cpp
src/activities/RustAppResources.cpp
src/activities/reader/RustEpubResources.cpp
lib/GfxRenderer/RustUiRenderer.cpp
src/activities/boot_sleep/StartupResources.cpp
src/components/UITheme.cpp
rust/crates/crust-sim/native/drawing.cpp
src/FontShaping.cpp
""".split()


def compile_object(cxx, source, out):
    obj = out / (source.stem + ".o")
    dep = obj.with_suffix(".d")
    recipe = obj.with_suffix(".cmd")
    command = [*cxx, "-MMD", "-MF", dep, "-c", source, "-o", obj]
    key = shlex.join(map(str, command))
    if obj.exists() and dep.exists() and recipe.exists() and recipe.read_text() == key:
        inputs = shlex.split(dep.read_text().replace("\\\n", " ").split(":", 1)[1])
        stamp = obj.stat().st_mtime_ns
        if all(Path(p).exists() and Path(p).stat().st_mtime_ns <= stamp for p in inputs):
            return obj
    recipe.unlink(missing_ok=True)
    subprocess.run(command, check=True)
    recipe.write_text(key)
    return obj


def build(out, keys):
    fonts = out / "packed"
    script = ROOT / "lib/EpdFont/scripts/share_builtin_tables.py"
    subprocess.run([sys.executable, script, ROOT / "lib/EpdFont/builtinFonts", fonts], check=True)
    # The boot label is part of the oracle pixels.
    oracle = (ROOT / "platformio.ini").read_text().split("[env:ui_oracle]\n")[1].split("\n[")[0]
    version = re.search(r'-DCROSSPOINT_VERSION=\\"([^"]+)\\"', oracle)[1]
    dirs = [NATIVE / "include", fonts, keys, ROOT / "src", ROOT / "lib"]
    for path in ["lib/*/include", "lib/*/src", "lib/*", "rust/crates/*/include", "freeink-sdk/libs/*/*/include"]:
        dirs.extend(sorted(p for p in ROOT.glob(path) if p.is_dir()))
    cxx = ["clang++", "-std=c++20", "-Os", "-fno-exceptions", "-DARDUINO", "-DCONFIG_IDF_TARGET_ESP32C3=1",
           "-DFREEINK_DEVICE_X4=1", "-DFREEINK_DEVICE_X3=1", "-DFREEINK_UC8253_RESIDENT_ONLY=1",
           "-DFREEINK_BAND_ONLY=1", "-DXP_SD_FONT_CATALOG", "-DEINK_DISPLAY_SINGLE_BUFFER_MODE",
           "-DCROSSPOINT_PACKED_BUILTIN_FONTS", f'-DCROSSPOINT_VERSION="{version}"',
           *(f"-I{p}" for p in dirs)]
    return [compile_object(cxx, ROOT / path, out) for path in SOURCES]
