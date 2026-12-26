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
    return ('#include <LibraryFormat.h>\nnamespace library {\n' + reason +
            '}\nstatic void reason(unsigned code) {trace("index rejected: %s", '
            'library::clixValidityName(static_cast<library::ClixValidity>(code)));}\n' +
            "namespace FsHelpers {\n" + section(
        (ROOT / "lib/FsHelpers/FsHelpers.h").read_text(), "bool naturalLess(", "void sortFileList(") + order + "}\n" +
            section(book, "namespace {", "bool isBookCacheDirectoryName") +
            header[header.index("class EndOfBookOptions {"):] +
            end[end.index("void EndOfBookOptions::loadOnce"):]+ "\n" +
            (HERE / "native.inc").read_text())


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
        assert b"row Home" in reference and b"action 3" in reference and b"action 4" in reference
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
            ("fullPath(result.open_row)", 'std::string("gone")'),
        ]:
            assert candidate.count(needle) == 1
            assert run(candidate.replace(needle, change)) != reference, needle
            print("caught", needle)
        print(reference.count(b"case "), "traces,", reference.count(b"refused "), "checked refusals,",
              reference.count(b"fatal.new"), "throwing refusals")


if __name__ == "__main__":
    main()
