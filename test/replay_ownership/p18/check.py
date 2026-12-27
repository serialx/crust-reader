"""Run the shipping EPUB page replay and its registry against the real detached rows.

With --faults, also check that seeded defects in the shipping files fail.
"""
from concurrent.futures import ThreadPoolExecutor
import os
from pathlib import Path
import subprocess
import sys
from tempfile import TemporaryDirectory

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[2]
sys.path[:0] = [str(HERE.parent), str(ROOT / "test/reader_lifecycle")]
from list_source import list_source
from test_popup_resource import definition, replace_once


def between(text, start, end):
    assert text.count(start) == 1, start
    first = text.index(start)
    return text[first:text.index(end, first)]


FAULTS = (
    ("exit keeps the registry", "            history::REGISTRY.store(ptr::null_mut(), Ordering::Relaxed);\n", ""),
    ("exit leaks the sleep page", "xp_epub_release_page(owned.sleep.get());", ""),
    ("another reader is admitted", "registry().is_some_and(|r| ptr::eq(r.images.reader.cast(), reader))",
     "{ let _ = reader; true }"),
    ("another reader closes the registry", "    if !ptr::eq(registry.images.reader.cast(), reader) {\n        return;\n    }\n    {",
     "    {"),
    ("another reader borrows the page", "if reader.is_some_and(|r| !ptr::eq(registry.images.reader.cast(), r)) {",
     "if reader.is_some_and(|_| false) {"),
    ("a borrow has no reference", "    retain(page.as_ref());\n    Some(page)", "    Some(page)"),
    ("the sleep end leaks the page", "            xp_epub_release_page(page.as_ptr());\n        }", "            let _ = page;\n        }"),
    ("the sleep end keeps its slot", "registry.sleep.replace(ptr::null_mut())", "registry.sleep.get()"),
    ("sleep goes on after its end", "registry.sleeping.set(false);", ""),
    ("several images are reopened alone", "if shared || registry().is_some_and(|r| r.images.count > 1) {", "if shared {"),
    ("a forgotten node stays open", "            item.page.set(ptr::null_mut());\n", ""),
    ("the renderer keeps a closed reader", "xp_native_source_forget(ptr::from_ref(reader).cast_mut().cast());", ""),
    ("the shown page is not published", "    forget(reader, false);\n", "    forget(reader, false);\n    if true {\n        return;\n    }\n", ),
)


def build(work, fault=None):
    app = ROOT / "rust/crates/xp-ffi/src/app"
    source = (ROOT / "src/activities/reader/RustEpubResources.cpp").read_text()
    white = (ROOT / "src/components/ResidentImageFrame.cpp").read_text()
    startup = (ROOT / "src/activities/boot_sleep/StartupResources.cpp").read_text()
    white_leaf = definition(source, 'extern "C" bool xp_native_reader_white(')
    (work / "native.inc").write_text("\n".join([
        definition(white, "struct WhitePage {") + ";",
        definition(white, "bool ResidentImageFrame::replayWhite("),
        white_leaf,
        definition(startup, 'extern "C" void xp_native_splash_adopt('),
    ]))

    css = (app.parent / "css.rs").read_text()
    (work / "boxed.rs").write_text(definition(css, "pub(crate) fn boxed<T>("))
    shown = (app / "scene/shown_list.rs").read_text()
    (work / "sleep_flag.rs").write_text(definition(shown, "pub(in crate::app) unsafe fn for_sleep("))
    listing = list_source()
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
    bands = (app / "epub/render_resources/bands.rs").read_text()
    # The test Reader embeds a zero-sized Resources to keep its C++ layout.
    mono = between(bands, "pub(in crate::app::epub) struct Mono", "pub(in crate::app::epub) struct FrozenPage")
    (work / "mono.rs").write_text(replace_once(mono, "&'static abi::Resources", "abi::Resources"))
    pages = (app / "epub/render/pages.rs").read_text()
    if fault:
        pages = replace_once(pages, *fault)
    (work / "app/epub/render/pages.rs").write_text(pages)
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
    return subprocess.run([exe], capture_output=bool(fault), timeout=60)


if __name__ == "__main__":
    with TemporaryDirectory() as directory:
        build(Path(directory)).check_returncode()
        if "--faults" in sys.argv[1:]:
            def reject(index):
                copy = Path(directory) / str(index)
                copy.mkdir()
                return build(copy, FAULTS[index][1:]).returncode

            with ThreadPoolExecutor(4) as pool:
                for fault, code in zip(FAULTS, pool.map(reject, range(len(FAULTS)))):
                    assert code, f"accepted: {fault[0]}"
                    print(f"Rejected: {fault[0]}")
