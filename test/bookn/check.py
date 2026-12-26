"""J5D end menu. Compile the reference independently and reject planted errors."""
from pathlib import Path
import os
import subprocess
import sys
import tempfile

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[1]
sys.path.insert(0, str(ROOT / "test"))
from rust_host import cxx_command

OLD = HERE / "frozen"
TARGET = ROOT / "build/bookn"


def section(source, first, end):
    i = source.index(first)
    return source[i:source.index(end, i)]


def native(old):
    reader = OLD if old else ROOT / "src/activities/reader"
    util = OLD if old else ROOT / "src/util"
    book = (util / "BookPhysical.cpp").read_text()
    header = (reader / "EndOfBookOptions.h").read_text()
    end = (reader / "EndOfBookOptions.cpp").read_text()
    order = (OLD / "order.inc").read_text() if old else section(
        (ROOT / "lib/FsHelpers/FsHelpers.cpp").read_text(),
        "bool naturalLess(", "std::string getFileNameWithoutExtension(")
    library = OLD if old else ROOT / "lib/LibraryIndex"
    reason = section((library / "LibraryReaderAbi.cpp").read_text(),
                     "const char* clixValidityName(", "}  // namespace library")
    return "".join((
        '#include <LibraryFormat.h>\nnamespace library {\n', reason, '}\n',
        'static void reason(unsigned code) {trace("index rejected: %s", '
        'library::clixValidityName(static_cast<library::ClixValidity>(code)));}\n',
        "namespace FsHelpers {\n",
        section((ROOT / "lib/FsHelpers/FsHelpers.h").read_text(),
                "bool naturalLess(", "void sortFileList("),
        order, "}\n",
        section(book, "namespace {", "bool isBookCacheDirectoryName"),
        header[header.index("class EndOfBookOptions {"):],
        end[end.index("void EndOfBookOptions::loadOnce"):], "\n",
        (HERE / "native.inc").read_text(),
    ))


def main():
    subprocess.run(["cargo", "build", "--manifest-path", ROOT / "rust/Cargo.toml",
                    "--locked", "-p", "xp-ui", "--features", "legacy-reader-oracles",
                    "--target-dir", TARGET], check=True)
    with tempfile.TemporaryDirectory() as tmp:
        work = Path(tmp)
        (work / "lib.rs").write_text("extern crate xp_ui;")
        archive = work / "menu.a"
        subprocess.run(["rustc", "--edition=2021", "--crate-type=staticlib", "-Cpanic=abort",
                        "--extern", f"xp_ui={TARGET}/debug/libxp_ui.rlib", "-L", f"dependency={TARGET}/debug/deps",
                        work / "lib.rs", "-o", archive], check=True)

        def run(code):
            (work / "menu.inc").write_text(code)
            exe = work / "test"
            subprocess.run([*cxx_command(), "-std=c++20", "-O1", "-I", work, "-I", OLD,
                            "-I", ROOT / "rust/crates/xp-ffi/include", "-I", ROOT / "lib/LibraryIndex",
                            "-I", ROOT / "test/font_cache/legacy", "-I", ROOT / "test/sdfont_legacy/abi",
                            "-I", ROOT / "test/vector_font/legacy", HERE / "menu.cpp", archive,
                            "-Wl,-dead_strip" if sys.platform == "darwin" else "-Wl,--gc-sections",
                            "-o", exe], check=True)
            return subprocess.check_output([exe])

        reference = run(native(True))
        if os.getenv("BOOKN_TRACE"):
            Path(os.environ["BOOKN_TRACE"]).write_bytes(reference)
        assert b"open /B2.md missing" in reference and b"refused 500" in reference
        assert b"OOM: 500 bytes" in reference and b"Cannot open folder:" in reference
        # Both ends of the menu wrap. Opening a removed row must still hand
        # off the exact path. The menu does not re-check or skip ahead.
        assert (b"row B2\nrow Home\nsource a.xtch\n"
                b"action 1 selected 1\naction 3 selected 1\naction 1 selected 0\n"
                b"action 2 selected 0\nopen /B2.md missing\n") in reference
        assert b"action 4 selected 3" in reference
        assert b"action 3 selected 3\naction 1 selected 0" in reference
        assert "row tome-été-numéro-十二".encode() in reference
        assert b"row " + b"w" * 494 + b"\n" in reference and b"row uuuu" not in reference
        assert b"fatal.new" in reference and b"owner refused" in reference
        candidate = native(False)
        live = run(candidate)
        if live != reference:
            from itertools import zip_longest
            for i, (a, b) in enumerate(zip_longest(reference.splitlines(), live.splitlines())):
                if a != b:
                    raise AssertionError((i, a, b))
        for needle, change in [
            ('return "bad magic";', 'return "magic";'),
            ("!less(name, result.back())", "less(result.back(), name)"),
            ("!SETTINGS.showHiddenFiles", "false"),
            ("rowLabels[rowCount++] = homeLabel;", 'rowLabels[rowCount++] = "Other";'),
            ("fullPath(result.open_row)", 'std::string("gone")'),
        ]:
            assert candidate.count(needle) == 1
            assert run(candidate.replace(needle, change)) != reference, needle
            print("caught", needle)
        cases = reference.split(b"case ")[1:]
        owners = sum(b"owner refused" in case for case in cases)
        buffers = sum(b"refused 500" in case for case in cases)
        throwing = sum(b"fatal.new" in case for case in cases)
        assert len(cases) == 2 * owners + buffers + throwing
        print(len(cases), "traces,", owners, "owner refusals,", buffers, "scratch refusals,",
              throwing, "throwing refusals")


if __name__ == "__main__":
    main()
