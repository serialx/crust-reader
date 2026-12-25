#!/usr/bin/env python3
"""Change the pinned C++ page in one place at a time; the comparison must notice each change.

Usage: faults.py BUILD_DIR [-j N]   (after building ViewerPageDiff there)
"""
import argparse
import json
import shlex
import subprocess
import sys
import tempfile
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

HERE = Path(__file__).resolve().parent
PAGE, PACK = "reference/ViewerImagePresentation.cpp", "parent.cpp"
PARTS = [[what, str(part)] for part in range(4) for what in ("streams", "sizes", "refused")]
FAULTS = [
    (PAGE, "((width + 4) / 5) * 12 + 7) / 8", "((width + 4) / 5) * 12 + 8) / 8"),
    (PAGE, "renderer.getWriteOriginY() != 0", "renderer.getWriteOriginY() < 0"),
    (PAGE, "renderer.getRenderMode() != GfxRenderer::BW", "renderer.getRenderMode() > 1"),
    (PAGE, "renderer.grayPlanesAreAbsolute() ||", ""),
    (PAGE, "width > renderer.getScreenWidth() - x", "width > renderer.getScreenWidth()"),
    (PAGE, "x < 0 || y < 0 ||\n", "x < 0 ||\n"),
    (PAGE, "(len != 2 ||", "(len < 1 ||"),
    (PAGE, "bytes[1] != (dim >> 8)", "false"),
    (PAGE, "if (len > static_cast<size_t>(rowBytes * self.height - self.pixelBytes)) return false;",
     "if (len > static_cast<size_t>(rowBytes * self.height - self.pixelBytes)) return true;"),
    (PAGE, "if (offset == 0) memset(dest, 0, self.stride);", "memset(dest, 0, self.stride);"),
    (PAGE, "& 3) == 3) dest[x / 8]", "& 3) >= 2) dest[x / 8]"),
    (PAGE, "self.complete = false;\n      return true;", "return true;"),
    (PAGE, "bitmap.isTopDown() ? r : height - 1 - r", "r"),
    (PAGE, "output.shortage = true;", ""),
    (PAGE, "packing == Packing::ScaledGray ? 0 : 0xff", "0xff"),
    (PAGE, "gray && !display.isInverted()", "gray"),
    (PAGE, "gray && !display.isInverted()", "false"),
    (PAGE, "(dest[i] >> 1) & dest[i] & 0x55", "dest[i] & 0x55"),
    (PAGE, "(white * 3) ^ (invert ? 0xff : 0)", "white * 3"),
    (PAGE, "{1, 5, 25, 125, 625}", "{1, 5, 25, 125, 624}"),
    (PAGE, "(old ? 4 : 0)", "0"),
    (PAGE, "(group & 1) * 4", "0"),
    (PAGE, "(byte & ~(3 << shift)) | (level << shift)", "byte | (level << shift)"),
    (PAGE, "!pass || absolute ? 0xff : 0x00", "!pass ? 0xff : 0x00"),
    (PAGE, "rows(&t, x, y + first,", "rows(&t, x, y + first / 2,"),
    (PAGE, "edge + (target.originY + y) * EDGE", "edge + y * EDGE"),
    (PAGE, "{x, y, width, height, renderer.getOrientation()}", "{x, y, width, height, 0}"),
    (PAGE, "std::floor((logicalY - cropTop) * scale)", "std::ceil((logicalY - cropTop) * scale)"),
    (PACK, "if (enable) source.setDithering(false);", ""),
    (PACK, "scaled && source.hasGreyscale() && !invertBitmap", "scaled && !invertBitmap"),
    (PACK, "scaled && source.hasGreyscale() && !invertBitmap", "scaled && source.hasGreyscale()"),
    (PACK, "if (invertBitmap) page->flattenCover(true, 0, placement.height);", ""),
    (PACK, "s.gray ? Packing::TwoBit : Packing::Monochrome", "Packing::TwoBit"),
]


def seed(build, entries, link, index):
    name, old, new = FAULTS[index]
    source = HERE / name
    text = source.read_text()
    if text.count(old) != 1:
        return index, f"{text.count(old)} places have the text"
    entry = next(e for e in entries if e["file"] == str(source))
    with tempfile.TemporaryDirectory() as temporary:
        copy = Path(temporary) / source.name
        copy.write_text(text.replace(old, new))
        words = shlex.split(entry["command"])
        at = words.index("-o") + 1
        built, words[at] = words[at], str(copy.with_suffix(".o"))
        words = [str(copy) if w == str(source) else w for w in words] + ["-w", "-I", str(source.parent), "-I", str(HERE)]
        done = subprocess.run(words, cwd=entry["directory"], capture_output=True, text=True)
        if done.returncode:
            return index, "does not compile\n" + done.stderr[-2000:]
        program = Path(temporary) / "diff-test"
        words = [str(copy.with_suffix(".o")) if w == built else w for w in link]
        words[words.index("-o") + 1] = str(program)
        done = subprocess.run(words, cwd=build / "viewer_page", capture_output=True, text=True)
        if done.returncode or str(copy.with_suffix(".o")) not in words:
            return index, "does not link\n" + done.stderr[-2000:]
        for part in PARTS:
            if subprocess.run([program, *part], capture_output=True).returncode:
                return index, None
        return index, "not noticed"


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("build", type=Path)
    parser.add_argument("-j", type=int, default=6)
    args = parser.parse_args()
    build = args.build.resolve()
    entries = json.loads((build / "compile_commands.json").read_text())
    link = shlex.split((build / "viewer_page/CMakeFiles/ViewerPageDiff.dir/link.txt").read_text())
    missed = 0
    with ThreadPoolExecutor(args.j) as pool:
        for index, problem in pool.map(lambda i: seed(build, entries, link, i), range(len(FAULTS))):
            name, old, new = FAULTS[index]
            print(f"{'MISSED ' + problem if problem else 'noticed'}: {name}: {old!r} -> {new!r}", flush=True)
            missed += bool(problem)
    print(f"{len(FAULTS) - missed} of {len(FAULTS)} noticed")
    return bool(missed)


if __name__ == "__main__":
    sys.exit(main())
