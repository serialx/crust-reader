"""J5D end menu. Compile the reference independently and reject planted errors."""
from pathlib import Path
import os
import shutil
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


def frozen():
    book = (OLD / "BookPhysical.cpp").read_text()
    header = (OLD / "EndOfBookOptions.h").read_text()
    end = (OLD / "EndOfBookOptions.cpp").read_text()
    order = (OLD / "order.inc").read_text()
    reason = section((OLD / "LibraryReaderAbi.cpp").read_text(),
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


def candidate(work):
    src = ROOT / "rust/crates/xp-ffi/src"
    rs, library = work / "app/epub", work / "library"
    rs.mkdir(parents=True)
    library.mkdir()
    abi = (src / "app/epub/abi.rs").read_text()
    (rs / "abi.rs").write_text(
        "use crate::app::abi::Text as XpAppText; pub struct XpEpubLeaves;\n" +
        section(abi, "#[repr(u8)]\npub enum EndPhase", "const _: () = {"))
    shutil.copy(src / "app/result.rs", work / "app")
    shutil.copy(src / "library/card.rs", library)
    builder = (src / "library/builder.rs").read_text()
    (library / "builder.rs").write_text(
        section(builder, "fn ext(name:", "fn hidden(") +
        section(builder, "pub(crate) fn supported", "struct Index") +
        "#[repr(C)] pub struct Stats {pub reused:u16,pub parsed:u16,pub walk_ms:u32}")
    shutil.copy(HERE / "host.rs.in", work / "lib.rs")
    # The host catches throwing new. Permit only the test seams to unwind.
    menu = (src / "app/epub/end_menu.rs").read_text().replace('extern "C"', 'extern "C-unwind"')
    log = (src / "library/log.rs").read_text()
    fs = (ROOT / "lib/FsHelpers/FsHelpers.cpp").read_text()
    storage = (ROOT / "src/activities/reader/RustEpubResources.cpp").read_text()
    card = (ROOT / "lib/LibraryIndex/LibraryCard.cpp").read_text()
    cpp = "".join((
        "#include <optional>\nnamespace FsHelpers {\n",
        section((ROOT / "lib/FsHelpers/FsHelpers.h").read_text(),
                "bool naturalLess(", "void sortFileList("),
        section(fs, "bool naturalLess(", "std::string getFileNameWithoutExtension("), "}\n",
        section(storage, "XpAppText text(const std::string&", "XpAppText text(const char*"),
        section(storage, "std::string owned(XpAppText", "std::string_view view(XpAppText"),
        "extern GfxRenderer renderer;\n",
        section(storage, "// Retain the card", "#endif  // End menu storage"),
        '\nextern "C" {\n',
        section(card, "bool xp_card_open", "bool xp_card_read_open"),
        section(card, "bool xp_card_next", "uint32_t xp_card_time"),
        section(card, "uint8_t* xp_card_zeroed", "void xp_card_error"), "}\n",
        section((ROOT / "src/activities/RustAppResources.cpp").read_text(),
                'extern "C" bool xp_book_show_hidden(', "const XpAppResources& rustAppResources("),
        (HERE / "candidate.inc").read_text(),
    ))
    return menu + (HERE / "bridge.rs.in").read_text(), log, cpp


def main():
    subprocess.run(["cargo", "build", "--manifest-path", ROOT / "rust/Cargo.toml",
                    "--locked", "-p", "xp-ui", "--features", "legacy-reader-oracles",
                    "--target-dir", TARGET], check=True)
    with tempfile.TemporaryDirectory(dir=Path.cwd()) as tmp:
        work = Path(tmp)
        (work / "lib.rs").write_text("extern crate xp_ui;")
        archive = work / "menu.a"
        def build(*flags):
            subprocess.run(["rustc", "--edition=2021", "--crate-type=staticlib", *flags,
                        "--extern", f"xp_ui={TARGET}/debug/libxp_ui.rlib", "-L", f"dependency={TARGET}/debug/deps",
                        work / "lib.rs", "-o", archive], check=True)

        def run(code):
            (work / "menu.inc").write_text(code)
            exe = work / "test"
            subprocess.run([sys.executable, ROOT / 'test/host_cxx.py', *cxx_command(), "-std=c++20", "-O1", "-I", work, "-I", OLD,
                            "-I", ROOT / "rust/crates/xp-ffi/include", "-I", ROOT / "lib/LibraryIndex",
                            "-I", ROOT / "test/font_cache/legacy", "-I", ROOT / "test/sdfont_legacy/abi",
                            "-I", ROOT / "test/vector_font/legacy", HERE / "menu.cpp", archive,
                            "-Wl,-dead_strip" if sys.platform == "darwin" else "-Wl,--gc-sections",
                            "-o", exe], cwd=work, check=True)
            return subprocess.check_output([exe])

        build("-Cpanic=abort")
        reference = run(frozen())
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
        def compare(menu, log, cpp):
            (work / "app/epub/end_menu.rs").write_text(menu)
            (work / "library/log.rs").write_text(log)
            build("-O")
            return run(cpp)

        sources = candidate(work)
        live = compare(*sources)
        if live != reference:
            from itertools import zip_longest
            for i, (a, b) in enumerate(zip_longest(reference.splitlines(), live.splitlines())):
                if a != b:
                    raise AssertionError((i, a, b))
        for needle, change in [
            ('c"bad magic"', 'c"magic"'),
            ("card::less(name, existing(2))", "!card::less(existing(2), name)"),
            ("!card::show_hidden()", "false"),
            ("home.data), home.len", '"Other"), 5'),
            ("frame->path = text(path);", "frame->path = text(n->source);"),
        ]:
            assert sum(s.count(needle) for s in sources) == 1
            assert compare(*(s.replace(needle, change) for s in sources)) != reference, needle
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
