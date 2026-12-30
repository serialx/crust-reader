"""Compare card bytes, ordered HAL effects, logs and names against fd624d61d."""
from contextlib import chdir
from pathlib import Path
import shutil
import subprocess as sp
import sys
from tempfile import TemporaryDirectory

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[1]
sys.path.insert(0, str(ROOT / "test"))
from host_cxx import build  # noqa: E402
from rust_host import cxx_command  # noqa: E402

OLD = HERE / "frozen"
FFI = ROOT / "rust/crates/xp-ffi"
LIB = ROOT / "lib/LibraryIndex"
STUBS = ROOT / "test/library_builder/stubs"


def card(work):
    # Instrument only a private copy of the shared fake. Record each write including
    # its offset and payload, even if a later write replaces the same bytes.
    source = (STUBS / "HalStorage.h").read_text()
    source = source.replace("../../hal_fake_strict.h", str(ROOT / "test/hal_fake_strict.h"))
    source = source.replace("namespace fake {", "namespace fake { inline std::vector<std::string> trace;")
    source = source.replace("files.clear();", "files.clear(); trace.clear();")
    for signature, event in [
        ("size_t write(const uint8_t* data, size_t size)", '"write " + path + std::to_string(pos) + std::string((const char*)data, size)'),
        ("bool rename(const char* from, const char* to)", 'std::string("rename ") + from + " " + to'),
        ("bool remove(const char* path)", 'std::string("remove ") + path'),
        ("bool mkdir(const char* path)", 'std::string("mkdir ") + path'),
        ("bool openFileForWrite(const char*, const char* path, HalFile& file)", 'std::string("create ") + path'),
    ]:
        anchor = signature + " {"
        assert source.count(anchor) == 1
        source = source.replace(anchor, anchor + " fake::trace.push_back(" + event + ");")
    source = source.replace("class HalStorage {\n public:", '''class HalStorage {
 public:
  bool removeDir(const char* p) { fake::trace.push_back(std::string("tree ") + p); return false; }''')
    for name in ["Arduino.h", "Memory.h", "LibraryMetadata.h"]:
        shutil.copy(STUBS / name, work)
    (work / "HalStorage.h").write_text(source)


def archive(work, old, deps, faults):
    source = work / "src"
    source.mkdir()
    shutil.copy(FFI / "src/system_items.rs", source)
    for name in ("library", "settings"):
        shutil.copytree(FFI / "src" / name, source / name)
        shutil.copy(FFI / "src" / (name + ".rs"), source)
    for file in (source / "settings").glob("*.rs"):
        prefix = "../../../../../test/"
        text = file.read_text()
        if prefix in text:
            file.write_text(text.replace(prefix, str(ROOT / "test") + "/"))
    if old:
        for name in ("library", "library/builder", "settings/recent"):
            shutil.copy(OLD / (Path(name).name + ".rs.txt"), source / (name + ".rs"))
    else:
        # The firmware gates next on the C3 display. Exercise the same label reader on the host.
        with (source / "library.rs").open("a") as library:
            library.write('\n#[path = "library/next.rs"]\npub(crate) mod next;\n')
        builder = source / "library/builder.rs"
        fixture = "test/library_builder.rs"
        builder.write_text(builder.read_text().replace("../../../../" + fixture, str(ROOT / "rust" / fixture)))
    if faults:
        for module, needle, replacement in (
            ("library/cache.rs", 'b"sleep_"', 'b"Sleep_"'),
            ("library/builder.rs", 'b"/.crosspoint/library.stage.f', 'b"/.crosspoint/wrong.stage.f'),
            ("settings/recent.rs", 'c"/.crosspoint/recent.json"', 'c"/.crosspoint/other.json"'),
        ):
            file = source / module
            text = file.read_text()
            assert text.count(needle) == 1
            file.write_text(text.replace(needle, replacement))
    code = (ROOT / "test/reader_persistence/stores/lib.rs").read_text().split("mod sleep_files;")[0]
    code = code.replace("../../../rust/crates/xp-ffi/src/settings.rs", "settings.rs")
    code = code.replace("../../../rust/crates/xp-ffi/src/", str(FFI / "src") + "/")
    code += """
mod library;
mod system_items;
mod app {
    pub mod abi {
        pub struct Resources;
        impl Resources {
            pub fn sleep_loading() {
                panic!("unexpected sleep join")
            }
        }
    }
    pub mod home_library {
        pub fn metadata(_: &[u8], _: bool) -> Result<Option<crate::library::builder::BookMetadata>, ()> {
            panic!("fixture metadata must come from the card")
        }
    }
}
"""
    if not old:
        code += """
#[no_mangle]
unsafe extern "C" fn home_test_sleep(path:*const i8) {
    library::cache::sleep_image_changed(std::ffi::CStr::from_ptr(path.cast()).to_bytes())
}
#[no_mangle]
unsafe extern "C" fn home_test_clear(path:*const i8, cache:*const i8, deleted:bool) {
    use std::ffi::CStr;
    library::cache::clear(CStr::from_ptr(path.cast()),CStr::from_ptr(cache.cast()),deleted)
}
#[no_mangle]
unsafe extern "C" fn xp_test_book_labels(folder:*const i8, current:*const i8, out:&mut library::next::Names) -> i32 {
    use std::ffi::CStr;
    library::next::read_labels(CStr::from_ptr(folder.cast()),CStr::from_ptr(current.cast()),out)
}
"""
    (source / "lib.rs").write_text(code)
    lib = work / "port.a"
    sp.run(["rustc", "--edition=2021", "--crate-type=staticlib", "-Cpanic=abort", "-O",
            "--cfg", 'feature="app-test"', "-L", f"dependency={deps}",
            *[arg for name in ("xp_core", "xp_ui", "crust_app", "crust_sys") for arg in ("--extern", f"{name}={deps.parent}/lib{name}.rlib")],
            source / "lib.rs", "-o", lib], check=True, cwd=ROOT / "rust")
    return lib


def run(work, old, deps, faults=False):
    lib = archive(work, old, deps, faults)
    common = [*cxx_command(), "-Wl,-dead_strip" if sys.platform == "darwin" else "-Wl,--gc-sections", "-std=c++20", "-O1", "-DXP_APP_TEST", "-DXP_LIBRARY_CAPTURE_LOGS",
              "-I", ROOT / "test/vector_font/legacy", "-I", ROOT / "test/sdfont_legacy/abi", "-I", ROOT / "test/font_cache/legacy", "-I", FFI / "include", "-I", ROOT / "test/support", "-I", ROOT / "src", "-I", ROOT / "src/util", "-I", LIB]
    def probe(name, sources, flags, args=()):
        exe = work / name
        with chdir(work.parent):
            build([*common, *flags, HERE / (name + ".cpp"), *sources, lib, "-o", exe])
        p = sp.run([exe, *args], check=True, capture_output=True)
        return p.stdout, p.stderr
    stubs = ROOT / "test/reader_persistence/stubs"
    shared = ROOT / "lib/Serialization"
    recent = probe("Recent", [OLD / "RecentBooksStore.cpp"] if old else
                   [ROOT / "src/RecentPhysical.cpp", shared / "PersistableStore.cpp", stubs / "Append.cpp"],
                   ["-I", stubs, "-I", ROOT / "test/settings_store/stubs", "-I", shared])
    card(work)
    flags = ["-I", work, "-I", ROOT / "lib/FsHelpers", "-I", STUBS]
    tree = probe("Tree", [OLD / "LibraryBuilder.cpp", OLD / "LibraryFormat.cpp"] if old else
                 [LIB / "LibraryCard.cpp", LIB / "LibraryReaderAbi.cpp"], flags,
                 [ROOT / "test/epubs/test_hidden.epub"])
    (work / "WString.h").write_text('#include <string>\nclass String : public std::string {};\n')
    fs = (ROOT / "lib/FsHelpers/FsHelpers.cpp").read_text()
    inc = '#include <FsHelpers.h>\nnamespace FsHelpers {\n' + fs[fs.index("bool naturalLess("):fs.index("std::string getFileNameWithoutExtension(")] + '}\n'
    if old:
        common[1:1] = ["-I", ROOT / "test/bookn/frozen"]
        finder = (OLD / "NextBookFinder.cpp").read_text()
        cache = (OLD / "BookCacheUtils.cpp").read_text()
        inc += finder[finder.index("namespace {"):finder.index("int32_t xp_native_next_labels")]
        inc += cache[cache.index("bool isBookCacheDirectoryName"):cache.index("void clearBookCache")]
        inc += cache[cache.index("void sleepImageChanged"):cache.index("static bool removeFileAndCache")]
        inc += cache[cache.index("void xp_web_clear_cache"):cache.index("void xp_web_sleep_image_changed")]
    else:
        flags.append("-DCANDIDATE")
        physical = (ROOT / "src/util/BookPhysical.cpp").read_text().split("// Book adapter")[1]
        inc += physical
        app = (ROOT / "src/activities/RustAppResources.cpp").read_text()
        inc += app[app.index('extern "C" bool xp_book_show_hidden('):app.index("const XpAppResources& rustAppResources(")]
        inc += '\nextern "C" void home_test_clear(const char*, const char*, bool);\n#define xp_web_clear_cache home_test_clear\n'
    (work / "book.inc").write_text(inc)
    books = probe("Books", [] if old else [LIB / "LibraryCard.cpp"], flags)
    return dict(tree=tree, recent=recent, books=books)


def compare(expected, actual):
    for name in expected:
        for field, a, b in zip(("bytes", "logs"), expected[name], actual[name]):
            if a != b:
                i = next((n for n, (x, y) in enumerate(zip(a, b)) if x != y), min(len(a), len(b)))
                raise ValueError(f"{name} {field} differ at {i}: {a[i:i+55]!r} vs {b[i:i+55]!r}")


def main():
    target = ROOT / "build/home1"
    sp.run(["cargo", "build", "--locked", "--target-dir", target, "-p", "xp-core", "-p", "xp-ui", "-p", "crust-app", "-p", "crust-sys"],
           cwd=ROOT / "rust", check=True)
    with TemporaryDirectory(dir=Path.cwd()) as directory:
        tmp = Path(directory)
        for name in ("original", "rust", "mutated"):
            (tmp / name).mkdir()
        before, after = [run(tmp / name, name == "original", target / "debug/deps") for name in ("original", "rust")]
        compare(before, after)
        mutated = run(tmp / "mutated", False, target / "debug/deps", faults=True)
        for name, (data, logs) in after.items():
            print(f"{name} matched {len(data)} data and {len(logs)} log bytes")
            for fault in (mutated[name][0], data[::-1]):
                try:
                    compare(before, {**after, name: (fault, logs)})
                except ValueError:
                    continue
                raise AssertionError("Missed planted corruption or reordering")


if __name__ == "__main__":
    main()
