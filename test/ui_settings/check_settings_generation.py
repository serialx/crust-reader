"""Run the same paint and pre-mutation borrow assertions against both revisions."""
from pathlib import Path
import re
import os
import shlex
import signal
import subprocess
import sys
import tempfile

ROOT = Path(__file__).resolve().parents[2]
HOST = Path(sys.argv[1]).resolve() if len(sys.argv) > 1 else ROOT / "build/test"
BASE = "4717cc1ccd182059364c41d5e5746ebe0d63745d"
OBJECT = "text_golden/CMakeFiles/ClockRolloverPixels.dir/ClockRolloverPixels.cpp.o"
DRIVER = r"""
#include <FontCacheManager.h>
#include <FontDecompressor.h>
#include <GfxRenderer.h>
#include <builtinFonts/all.h>
#include <fontIds.h>
#include <cassert>
void textGoldenGlyph(const EpdFontFamily&, uint32_t, int, int, EpdFontFamily::Style) {}
void textGoldenScaled(int,uint32_t,int,int,EpdFontFamily::Style) {}
void testRowsDuringPaint(GfxRenderer&, HalDisplay&);
int main() {
  HalDisplay display; GfxRenderer renderer(display); renderer.begin();
  static EpdFont regular(&ubuntu_10_regular); renderer.insertFont(UI_10_FONT_ID,EpdFontFamily(&regular));
  FontDecompressor d; assert(d.init()); FontCacheManager c(renderer.getFontMap(),renderer.getSdCardFonts(),renderer.getTtfFonts());
  c.setFontDecompressor(&d); renderer.setFontCacheManager(&c); testRowsDuringPaint(renderer, display);
}
"""


def validate_base(process):
    lines = process.stderr.splitlines()
    assertion = re.compile(r"(?=.*RowsDuringPaint\.cpp)(?=.*differences == 0)")
    if (process.returncode != -signal.SIGABRT or len(lines) < 2 or
            lines[0] != "Rebuild changed 151 bytes of the active settings frame" or not assertion.search("\n".join(lines[1:]))):
        raise SystemExit("Expected the base pixel mismatch at the row-generation assertion")


def main():
    if not (HOST / OBJECT).is_file():
        subprocess.run(["cmake", "--build", HOST, "--target", "ClockRolloverPixels", "-j3"], check=True)
    commands = subprocess.check_output(["ninja", "-t", "commands", "ClockRolloverPixels"], cwd=HOST, text=True)
    rows = [shlex.split(line) for line in commands.splitlines()]
    compile_row, = (row for row in rows if "-c" in row and "-MD" in row and OBJECT in row)
    flags = compile_row[:compile_row.index("-MD")]
    link = rows[-1]
    if link[:2] != [":", "&&"] or link[-2:] != ["&&", ":"] or OBJECT not in link:
        raise ValueError("Cannot identify the ClockRolloverPixels link command")
    with tempfile.TemporaryDirectory(prefix="fbf3-settings-generation-") as directory:
        work = Path(directory)
        driver = work / "main.cpp"
        driver.write_text(DRIVER)
        main_object = work / "main.o"
        subprocess.run([*flags, "-c", driver, "-o", main_object], cwd=HOST, check=True)
        for label in ("base", "tip"):
            folder = work / label
            folder.mkdir()
            source = ROOT
            if label == "base":
                source = folder
                for name in ("SettingsActivity.cpp", "SettingsActivity.h", "SettingsUiActivity.cpp"):
                    path = Path("src/activities/settings") / name
                    (source / path).parent.mkdir(parents=True, exist_ok=True)
                    content = subprocess.check_output(["git", "show", f"{BASE}:{path}"], cwd=ROOT)
                    (source / path).write_bytes(content)
            tests = ROOT / "test/ui_settings"
            subprocess.run([sys.executable, tests / "settings_rebuild_methods.py", source,
                            folder / "settings_rebuild_methods.inc"], check=True)
            defines = ["-DFBF_TEST_HISTORICAL_ROWS"] if label == "base" else []
            probe = folder / "probe.o"
            subprocess.run([*flags, *defines, "-I" + str(tests / "stubs"), "-I" + str(folder), "-c", tests / "RowsDuringPaint.cpp", "-o", probe],
                           cwd=HOST, check=True)
            cmd = link[2:-2]
            index = cmd.index(OBJECT)
            cmd[index:index+1] = [main_object, probe]
            executable = folder / "probe"
            cmd[cmd.index("-o") + 1] = executable
            subprocess.run(cmd, cwd=HOST, check=True)
            for borrow in (False, True):
                env = os.environ.copy()
                env.pop("FBF_TEST_ROW_BORROW", None)
                if borrow:
                    env["FBF_TEST_ROW_BORROW"] = "1"
                result = subprocess.run([executable], cwd=folder, env=env, capture_output=True, text=True, timeout=30)
                print(label, "borrow" if borrow else "pixels", "exit", result.returncode, result.stderr, flush=True)
                if label == "tip":
                    result.check_returncode()
                elif borrow:
                    if result.returncode != -signal.SIGABRT or "!owner.borrowed.load()" not in result.stderr:
                        raise SystemExit("Expected the base to enter the mutation while a row is borrowed")
                else:
                    validate_base(result)


if __name__ == "__main__":
    main()
