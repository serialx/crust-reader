"""Keep the Wi-Fi list, the transfer menu and the delete question after their activity.

The five kept modules, the renderer's record, the popup and the native receipt are the shipping
text. The two list builders and the native painter are stand-ins: a picture is one number, made
from every operand that the painter receives.
With --faults, also check that seeded defects in the shipping text fail.
"""
from concurrent.futures import ThreadPoolExecutor
import os
from pathlib import Path
import subprocess
import sys
from tempfile import TemporaryDirectory

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[2]
sys.path.insert(0, str(ROOT / "test/reader_lifecycle"))
from test_popup_resource import definition, replace_once  # noqa: E402
sys.path.insert(0, str(HERE.parent / "popup"))
from library import library  # noqa: E402

APP = ROOT / "rust/crates/xp-ffi/src/app"
MODULES = {
    "kept": APP / "scene/kept.rs",
    "kept_list": APP / "scene/kept_list.rs",
    "wifi": APP / "wifi/kept.rs",
    "modes": APP / "network_modes/kept.rs",
    "question": APP / "startup/replay/dialog/kept.rs",
}
COMPONENTS = ROOT / "src/components"
SCREENS = COMPONENTS / "NavigationList.cpp"
FAULTS = (
    ("options are kept without their texts", "kept_list", "p.kind > MESSAGE", "p.kind > 9"),
    ("a message drops the kept screen", "kept_list", "p.kind > MESSAGE", "p.kind >= MESSAGE"),
    ("a refused kind leaves the live list", "kept_list", "return kept::keep::<Picture<T>>(None);", "return;"),
    ("the picture loses its popups", "kept_list", "            ..shown.read()\n",
     "            popups: [Popup { message: ptr::null_mut(), value: 0, kind: 0 }; 2],\n            ..shown.read()\n"),
    ("the picture keeps the owner of its activity", "kept_list", "owner: Cell::new(ptr::null_mut()),", ""),
    ("the rebuilt list is not turned", "kept_list", "    (app.epub.render_orientation)(picture.orientation);\n", ""),
    ("the renderer stays turned", "kept_list",
     "rebuild(picture, ptr::from_mut(&mut rows).cast());\n    (app.epub.render_orientation)(current);\n",
     "rebuild(picture, ptr::from_mut(&mut rows).cast());\n    let _ = current;\n"),
    ("a changed picture is lent", "kept_list", "let ready = rebuild(picture, ptr::from_mut(&mut rows).cast());",
     "let ready = rebuild(picture, ptr::from_mut(&mut rows).cast()) || true;"),
    ("lent rows leak", "kept_list", "unsafe { (operations.release)(self.owner) }", ""),
    ("adopted rows are freed", "kept_list", "        rows.operations = ptr::null();\n", ""),
    ("the detached rows have another layout", "kept_list",
     "    flags: [bool; 2],\n    owner: Raw,\n    operations: *const Operations,\n",
     "    owner: Raw,\n    operations: *const Operations,\n    flags: [bool; 2],\n"),
    ("rows are painted at the first line", "kept_list", "(rows.owner, first, count)", "(rows.owner, 0, count)"),
    ("the temporary owner stays in the picture", "kept_list", "        self.receipt.owner.set(ptr::null_mut());\n", ""),
    ("another screen's receipt is kept", "wifi", "used == 0 || ", "used == 0 && "),
    ("the Wi-Fi texts of the frame are lost", "wifi", "text: (*text).operands,", "text: Default::default(),"),
    ("a refused Wi-Fi view keeps a list", "wifi", "        return;\n    };\n    let text", "        return kept_list::keep(slot, &LIST, || ());\n    };\n    let text"),
    ("another menu is kept", "modes", "recorded != 0 && xp_native_simple_current(slot)", "recorded != 0"),
    ("a menu without a receipt is kept", "modes", "recorded != 0 && ", ""),
    ("the menu scrolls again", "modes", "    shown.pending_scroll = 0;\n", ""),
    ("the menu follows its selection again", "modes", "    shown.follow = 0;\n", ""),
    ("unused menu commands are painted", "modes", "    commands.truncate(used);\n", ""),
    ("the menu's list leaks", "modes", "unsafe { xp_mode_rows_destroy(self.0.as_ptr()) }", ""),
    ("the title is borrowed", "question", "        ptr::copy_nonoverlapping(bytes.as_ptr(), copy.as_ptr(), bytes.len());\n        Some(Self(copy))",
     "        dealloc(copy.as_ptr(), Layout::for_value(bytes));\n        Some(Self(NonNull::new_unchecked(text.cast_mut())))"),
    ("the title leaks", "question", "            dealloc(self.0.as_ptr(), layout);\n", "            let _ = layout;\n"),
    ("another button is selected", "question", "question.selection,", "1 - question.selection,"),
    ("a refused title is an empty question", "question", "    if let Some(title) = Title::copy(body) {",
     "    let title = Title::copy(body).or_else(|| Title::copy(c\"\".as_ptr().cast()));\n    if let Some(title) = title {"),
)


def build(work, fault=None):
    text = {name: path.read_text() for name, path in MODULES.items()}
    if fault:
        text[fault[0]] = replace_once(text[fault[0]], *fault[1:])
    for name, module in text.items():
        (work / f"{name}.rs").write_text(module)
    renderer = (ROOT / "lib/GfxRenderer/GfxRenderer.h").read_text()
    start = renderer.index("  const PresentationSource* presentationSource() const {")
    (work / "publication.inc").write_text(renderer[start:renderer.index("#endif", start)])
    (work / "PresentationSource.h").write_text((ROOT / "lib/GfxRenderer/PresentationSource.h").read_text())
    header, screens = (COMPONENTS / "NavigationList.h").read_text(), SCREENS.read_text()
    (work / "list.inc").write_text(
        header[header.index("class NavigationList :"):header.rindex("#endif")] +
        screens[screens.index("NavigationList::NavigationList("):screens.rindex("#endif")])
    popup = (COMPONENTS / "PopupPresentation.cpp").read_text()
    (work / "popup.inc").write_text(popup[popup.index("extern \"C\" bool xp_screen_redraw("):popup.rindex("#endif")])
    (work / "leaves.inc").write_text(definition(
        (ROOT / "src/activities/reader/RustEpubResources.cpp").read_text(), 'extern "C" void xp_native_source_publish('))
    listing = (COMPONENTS / "ListBandPresentation.h").read_text()
    (work / "receipt.inc").write_text("#include \"world.inc\"\nstruct Shipping {\n" + "\n".join(
        definition(listing, name) + ";" for name in ("struct Popup {", "struct Receipt {")) + "\n};\n")
    # The renderer, popup and list world of the kept screens.
    (work / "world.inc").write_text((HERE.parent / "kept/Harness.h").read_text())
    (work / "allocate.rs").write_text(definition((APP / "stable_owner.rs").read_text(), "pub(crate) unsafe fn allocate<T>("))
    (work / "geometry.rs").write_text((APP / "epub/band_geometry.rs").read_text())
    (work / "source.rs").write_text((APP / "presentation_source.rs").read_text())
    (work / "probe.rs").write_text((HERE / "probe.rs").read_text().replace('path = "/', f'path = "{work}/'))
    warnings = "-Awarnings" if fault else "-Dwarnings"
    rust = ["rustc", "--edition=2021", "-Cpanic=abort", warnings, '--cfg=feature="display-uc8253"']
    for name in ("xp_ui", "xp_core"):
        subprocess.run([*rust, "--crate-type=rlib", f"--crate-name={name}", f"--cfg={name}", HERE / "models.rs",
                        "-o", work / f"lib{name}.rlib"], check=True, cwd=ROOT / "rust")
    archive = work / "probe.a"
    subprocess.run([*rust, "--crate-type=staticlib", "-L", work, "--extern", "xp_ui", "--extern", "xp_core",
                    *library(work, lambda path: text["kept"] if path == MODULES["kept"] else path.read_text()),
                    work / "probe.rs", "-o", archive], check=True, cwd=ROOT / "rust")
    exe = work / "kept"
    subprocess.run([os.environ.get("CXX", "c++"), "-std=c++20", "-O1", "-Wall", "-Wextra", "-Wno-unused-parameter",
                    "-Wno-unused-function", "-Wno-unused-variable", "-fsanitize=address,undefined",
                    "-DFREEINK_DEVICE_X3=1", "-DFREEINK_DRIVER_UC8253_X3=1", "-DCONFIG_IDF_TARGET_ESP32C3=1",
                    "-I", work, "-I", ROOT / "lib/GfxRenderer", "-I", ROOT / "lib/Memory",
                    "-I", ROOT / "rust/crates/xp-ffi/include", HERE / "Screens.cpp", archive, "-ldl", "-pthread",
                    "-o", exe], check=True)
    return subprocess.run([exe], capture_output=True, encoding="utf-8", timeout=60)


if __name__ == "__main__":
    with TemporaryDirectory() as directory:
        result = build(Path(directory))
        if result.returncode:
            raise SystemExit(result.stdout + result.stderr)
        print(result.stdout, end="")
        if "--faults" in sys.argv[1:]:
            def reject(index):
                copy = Path(directory) / str(index)
                copy.mkdir()
                return build(copy, FAULTS[index][1:]).returncode

            with ThreadPoolExecutor(4) as pool:
                for fault, code in zip(FAULTS, pool.map(reject, range(len(FAULTS)))):
                    assert code, f"accepted: {fault[0]}"
                    print(f"Rejected: {fault[0]}")
