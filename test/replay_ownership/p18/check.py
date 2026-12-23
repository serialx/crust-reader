"""Run the shipping EPUB page replay against the native registry mirror and the real detached rows."""
import os
from pathlib import Path
import subprocess
import sys
from tempfile import TemporaryDirectory

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[2]
sys.path.insert(0, str(ROOT / "test/reader_lifecycle"))
from test_popup_resource import definition, replace_once


def between(text, start, end):
    assert text.count(start) == 1, start
    first = text.index(start)
    return text[first:text.index(end, first)]


def build(work):
    app = ROOT / "rust/crates/xp-ffi/src/app"
    source = (ROOT / "src/activities/reader/RustEpubResources.cpp").read_text()
    white = (ROOT / "src/components/ResidentImageFrame.cpp").read_text()
    startup = (ROOT / "src/activities/boot_sleep/StartupResources.cpp").read_text()
    end = "static_assert(std::is_standard_layout_v<OpenReaderPage> && sizeof(OpenReaderPage) == 2 * sizeof(void*));"
    native = between(source, "namespace {\nstruct ReleaseFrozenPage", end) + end + "\n}\n"
    (work / "native.inc").write_text("\n".join([
        definition(white, "struct WhitePage {") + ";",
        definition(white, "bool ResidentImageFrame::replayWhite("),
        native,
        definition(source, 'extern "C" XpFrozenEpubPage* xp_native_sleep_take_page()'),
        definition(startup, 'extern "C" void xp_native_splash_adopt('),
    ]))

    listing = (app / "scene/list.rs").read_text()
    (work / "list.rs").write_text(
        between(listing, "pub(in crate::app) type Use", "    fn freeink_x3_abandon_band") + "}\n")
    history = (ROOT / "rust/crates/xp-ffi/src/page_render/images/resident/history.rs").read_text()
    images = "\n".join([
        between(history, "pub(crate) enum Fingerprints", "impl Fingerprints"),
        between(history, "#[repr(C)]\npub(crate) struct ReaderImages", "// The caller holds the render lock"),
        replace_once(between(history, "pub(crate) fn publish(layout", "pub(super) fn expected"),
                     '    #[cfg(not(target_os = "none"))]\n    let _ = (layout, values);\n', ""),
    ])
    (work / "history.rs").write_text(replace_once(images, '#[cfg(target_os = "none")]\nimpl', "impl")
                                     .replace('    #[cfg(target_os = "none")]\n', "")
                                     .replace('#[cfg(target_os = "none")]\n', ""))
    render = (app / "epub/render.rs").read_text()
    (work / "references.rs").write_text(
        between(render, "    // The C3 target uses the compiler atomic runtime", "    // Keep private page types"))
    (work / "app/epub/render").mkdir(parents=True)
    (work / "app/epub/render/pages.rs").write_text((app / "epub/render/pages.rs").read_text())
    (work / "app/stable_owner.rs").write_text((app / "stable_owner.rs").read_text())
    (work / "probe.rs").write_text((HERE / "probe.rs").read_text())

    lib = work / "probe.a"
    subprocess.run(["rustc", "--edition=2021", "--crate-type=staticlib", "-Cpanic=abort", "-Cdebug-assertions=on",
                    work / "probe.rs", "-o", lib], check=True, cwd=ROOT / "rust")
    exe = work / "probe"
    subprocess.run([os.environ.get("CXX", "c++"), "-std=c++20", "-pthread", "-DFREEINK_DEVICE_X3=1",
                    "-I", ROOT / "lib/GfxRenderer", "-I", ROOT / "lib/Memory",
                    "-I", ROOT / "rust/crates/xp-ffi/include", "-I", ROOT / "freeink-sdk/libs/ui/FreeInkUI/include",
                    "-I", work, HERE / "Pages.cpp", lib, "-o", exe], check=True)
    subprocess.run([exe], check=True, timeout=60)


if __name__ == "__main__":
    with TemporaryDirectory() as directory:
        build(Path(directory))
