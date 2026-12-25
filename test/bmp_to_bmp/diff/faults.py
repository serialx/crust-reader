#!/usr/bin/env python3
"""Change the pinned C++ in one place at a time; the comparison must notice each change.

Usage: faults.py BUILD_DIR [-j N]   (after building BitmapReaderDiff there)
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
REFERENCE = HERE.parent / "reference"
PARTS = [["memory"], ["rows", "1"], ["rows", "2"], ["rows", "4"], ["rows", "8"], ["rows", "24"], ["rows", "32"],
         ["sizes"], ["large"], ["damaged", "0"], ["converted", "1"], ["converted", "8"], ["converted", "24"],
         ["converted-damage", "0"], ["converted-damage", "1"]]
# file, text, replacement
FAULTS = [
    ("Bitmap.cpp", "file.seekCur(8)", "file.seekCur(9)"),
    ("Bitmap.cpp", "biSize < 40", "biSize < 41"),
    ("Bitmap.cpp", "colorsUsed > 256u", "colorsUsed > 255u"),
    ("Bitmap.cpp", "colorsUsed == 0 && bpp <= 8", "colorsUsed == 0 && bpp <= 4"),
    ("Bitmap.cpp", "bpp == 32 && comp == 3", "bpp >= 24 && comp == 3"),
    ("Bitmap.cpp", "width > MAX_IMAGE_WIDTH ||", "width >= MAX_IMAGE_WIDTH ||"),
    ("Bitmap.cpp", "height > MAX_IMAGE_HEIGHT", "height >= MAX_IMAGE_HEIGHT"),
    ("Bitmap.cpp", "14ULL + biSize", "14ULL + 40"),
    ("Bitmap.cpp", "lum > reconstructed + 21", "lum > reconstructed + 20"),
    ("Bitmap.cpp", "lum + 21 < reconstructed", "lum + 22 < reconstructed"),
    ("Bitmap.cpp", "rowBytesSz * 128 : 8192", "rowBytesSz * 128 : 8191"),
    ("Bitmap.cpp", "rowWindowFailed = true;", "rowWindowFailed = false;"),
    ("Bitmap.cpp", "77u * rgb[2]", "78u * rgb[2]"),
    ("Bitmap.cpp", "0xff << (2 * (4 - width % 4))", "0xff"),
    ("Bitmap.cpp", "if (bitShift != 6)", "if (bitShift < 4)"),
    ("Bitmap.cpp", "offset > UINT32_MAX ||", ""),
    ("Bitmap.cpp", "if (dithering || fileRow < 0", "if (fileRow < 0"),
    ("Bitmap.cpp", "const uint64_t fileRow = topDown ? y : height - 1 - y;", "const uint64_t fileRow = y;"),
    ("Bitmap.cpp", "if (atkinsonDitherer) atkinsonDitherer->reset();", ""),
    ("Bitmap.cpp", "if (y < 0 || y >= height) return", "if (y < 0 || y > height) return"),
    ("Bitmap.cpp", "<= file.fileSize64()", "< file.fileSize64()"),
    ("Bitmap.cpp", "width, originalThresholds);\n      if (!atk", "width, false);\n      if (!atk"),
    ("Quantize.cpp", "gray < 45", "gray < 46"),
    ("Quantize.cpp", "gray < 70", "gray < 69"),
    ("Quantize.cpp", "gray < 140", "gray < 141"),
    ("Ditherers.h", "adjusted < 55", "adjusted < 56"),
    ("Ditherers.h", "quantizedValue = 90;", "quantizedValue = 98;"),
    ("Ditherers.h", "value * 2 >= levels", "value * 2 > levels"),
    ("Ditherers.h", "errorRow2[x + 2] += error;  // Two rows down", ""),
    ("BmpToBmpConverter.cpp", "(2 * i + 1) * src - dst) * 128", "(2 * i + 1) * src - dst) * 127"),
    ("BmpToBmpConverter.cpp", "std::max<int64_t>(0, ", "std::max<int64_t>(-9999, "),
    ("BmpToBmpConverter.cpp", "topDown ? -height : height", "height"),
    ("BmpToBmpConverter.cpp", "srcW == dstW && srcH == dstH", "srcW == dstW"),
    ("BmpToBmpConverter.cpp", "std::max(y0 + 1, (outY + 1)", "std::max(y0 + 2, (outY + 1)"),
    ("BmpToBmpConverter.cpp", "topDown ? k : y0 + y1 - 1 - k", "k"),
    ("BmpToBmpConverter.cpp", "sum / (x1 - x0)", "(sum + 1) / (x1 - x0)"),
    ("BmpToBmpConverter.cpp", "adjustPixel(accum[x]) >= 128", "adjustPixel(accum[x]) >= 256"),
    ("BmpToBmpConverter.cpp", "row1[x1] * wx", "row1[x0] * wx"),
    ("BmpToBmpConverter.cpp", "loaded[0] == keep ? 1 : 0", "0"),
    ("BmpToBmpConverter.cpp", "layout.sourceY + y", "y"),
    ("BmpToBmpConverter.cpp", "if (!src.hasCompletePixelData()) return false;", ""),
    ("BmpToBmpConverter.cpp", "src.getWidth()) * 2;", "src.getWidth()) * 3;"),
    ("BmpToBmpConverter.cpp", "(i & 63) == 63", "(i & 63) == 0"),
    ("BmpToBmpConverter.cpp", "if (bmpOut.write(outRow.get(), outRowBytes) != outRowBytes)", "if (!bmpOut.write(outRow.get(), outRowBytes) && i < 3)"),
    ("Ditherers.h", "if (adjusted < 128) {", "if (adjusted <= 128) {"),
    ("RowWindow.h", "const size_t leftover = len_ - pos_;", "const size_t leftover = 0;"),
    ("RowWindow.h", "if (len_ < rowBytes) return false;", "if (len_ == 0) return false;"),
]


def output(entry):
    words = shlex.split(entry["command"])
    return str((Path(entry["directory"]) / words[words.index("-o") + 1]))


def seed(build, commands, link, index):
    name, old, new = FAULTS[index]
    with tempfile.TemporaryDirectory() as temporary:
        copy = Path(temporary) / "bmp_to_bmp" / "reference"
        copy.mkdir(parents=True)
        for file in REFERENCE.iterdir():
            text = file.read_text()
            if file.name == name:
                # The 1-bit and 2-bit ditherers share lines; change both.
                if old not in text:
                    return index, "the text to change is gone"
                text = text.replace(old, new)
            (copy / file.name).write_text(text)
        (copy.parent / "diff").symlink_to(HERE)
        objects = {}
        for source, command in commands.items():
            output = Path(temporary) / (source.replace("/", "_") + ".o")
            words = shlex.split(command["command"])
            objects[words[words.index("-o") + 1]] = str(output)
            words[words.index("-o") + 1] = str(output)
            original = str(HERE.parent / source)
            words = [str(copy.parent / source) if w == original else w for w in words]
            words = [f"-I{copy}" if w == f"-I{REFERENCE}" else w for w in words]
            # -iquote cannot help here: "../reference/x.h" is relative to the real file.
            if source.startswith("diff/"):
                real = Path(temporary) / "bmp_to_bmp" / ("copy_" + Path(source).name)
                text = (HERE.parent / source).read_text()
                for header in ("side.inc", "trace.h"):
                    text = text.replace(f'"{header}"', f'"{HERE / header}"')
                real.write_text(text.replace("../reference/", "reference/"))
                words = [str(real) if w == str(copy.parent / source) else w for w in words]
            done = subprocess.run(words, cwd=command["directory"], capture_output=True, text=True)
            if done.returncode:
                return index, "does not compile\n" + done.stderr[-2000:]
        program = Path(temporary) / "diff-test"
        words = [objects.get(w, w) for w in link]
        if not set(objects.values()) <= set(words):
            return index, "is not in the link"
        words[words.index("-o") + 1] = str(program)
        done = subprocess.run(words, cwd=build / "bmp_to_bmp", capture_output=True, text=True)
        if done.returncode:
            return index, "does not link\n" + done.stderr[-2000:]
        for part in PARTS:
            if subprocess.run([program, *part], capture_output=True).returncode:
                return index, None
        return index, "not noticed"


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("build", type=Path)
    parser.add_argument("-j", type=int, default=6)
    parser.add_argument("--only", default="", help="text in the changed line")
    args = parser.parse_args()
    build = args.build.resolve()
    entries = json.loads((build / "compile_commands.json").read_text())
    commands = {}
    targets = tuple(str(build / f"bmp_to_bmp/CMakeFiles/{name}.dir/") for name in ("bitmap_parent", "BitmapReaderDiff"))
    for entry in entries:
        for source in ("diff/main.cpp", "diff/parent.cpp", "reference/Bitmap.cpp", "reference/Quantize.cpp",
                       "reference/BmpToBmpConverter.cpp"):
            # Other tests compile the same reference files.
            if entry["file"] == str(HERE.parent / source) and output(entry).startswith(targets):
                commands[source] = entry
    if len(commands) != 5:
        sys.exit(f"Build BitmapReaderDiff first. Found only {sorted(commands)}")
    link = shlex.split((build / "bmp_to_bmp/CMakeFiles/BitmapReaderDiff.dir/link.txt").read_text())
    chosen = [i for i, fault in enumerate(FAULTS) if args.only in fault[1]]
    missed = 0
    with ThreadPoolExecutor(args.j) as pool:
        for index, problem in pool.map(lambda i: seed(build, commands, link, i), chosen):
            name, old, _ = FAULTS[index]
            print(f"{'MISSED ' + problem if problem else 'noticed'}: {name}: {old!r}", flush=True)
            missed += bool(problem)
    print(f"{len(chosen) - missed} of {len(chosen)} noticed")
    return bool(missed) or not chosen


if __name__ == "__main__":
    sys.exit(main())
