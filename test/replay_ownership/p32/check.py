"""Keep the Wi-Fi list and the transfer menu after their activity.

The five kept modules, the renderer's record, the popup and the native receipt are the shipping
text. The two list builders and the painters are stand-ins: a picture is one number, made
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
    "memo": APP / "scene/list/memo.rs",
    "wifi": APP / "wifi/kept.rs",
    "modes": APP / "network_modes/kept.rs",
}
COMPONENTS = ROOT / "src/components"
RECORDER = HERE.parent / "reference/recorder/components"  # The last native list.
FAULTS = (
    ("lent rows leak", "kept_list", "unsafe { (operations.release)(self.owner) }", ""),
    ("adopted rows are freed", "kept_list", "        rows.operations = ptr::null();\n", ""),
    ("the detached rows have another layout", "kept_list",
     "    flags: [bool; 2],\n    owner: Raw,\n    operations: *const Operations,\n",
     "    owner: Raw,\n    operations: *const Operations,\n    flags: [bool; 2],\n"),
    ("rows are painted at the first line", "kept_list", "(rows.owner, first, count)", "(rows.owner, 0, count)"),
    ("options above a Rust list are kept", "memo", "memo.receipt.has_options()", "false"),
    ("a refused Rust list leaves the live one", "memo", "return kept::keep::<Kept<T>>(None);", "return;"),
    ("a Rust picture loses its receipt", "memo", "memo: *memo,", "memo: Memo::default(),"),
    ("a Rust list is recorded in the current orientation", "memo", "kept.orientation, visit", "target().glyphs.orientation, visit"),
    ("a changed Rust picture is lent", "kept_list", "let ready = rebuild(ptr::from_mut(&mut rows).cast());",
     "let ready = rebuild(ptr::from_mut(&mut rows).cast()) || true;"),
    ("a Rust list leaves the renderer turned", "kept_list",
     "rebuild(ptr::from_mut(&mut rows).cast());\n    (app.epub.render_orientation)(current);\n",
     "rebuild(ptr::from_mut(&mut rows).cast());\n    let _ = current;\n"),
    ("another screen's list is kept", "wifi", "!xp_native_simple_current(shown.cast())", "shown.is_null()"),
    ("the Wi-Fi texts of the frame are lost", "wifi", "text: wifi.kept_text(),", "text: Default::default(),"),
    ("a refused Wi-Fi view keeps a list", "wifi", "        return;\n    };\n    memo", "        return memo::keep(memo, &LIST, || ());\n    };\n    memo"),
    ("another menu is kept", "modes", "recorded != 0 && xp_native_simple_current(slot)", "recorded != 0"),
    ("a menu without a receipt is kept", "modes", "recorded != 0 && ", ""),
    ("the menu scrolls again", "modes", "    shown.pending_scroll = 0;\n", ""),
    ("the menu follows its selection again", "modes", "    shown.follow = 0;\n", ""),
    ("unused menu commands are painted", "modes", "    commands.truncate(used);\n", ""),
    ("the menu's list leaks", "modes", "*modes, &commands, out", "*Box::leak(modes), &commands, out"),
)


def native_object(work):
    # Each fault edits a Rust module. The native receipt and painters are identical.
    renderer = (ROOT / "lib/GfxRenderer/GfxRenderer.h").read_text()
    start = renderer.index("  const PresentationSource* presentationSource() const {")
    (work / "publication.inc").write_text(renderer[start:renderer.index("#endif", start)])
    (work / "PresentationSource.h").write_text((ROOT / "lib/GfxRenderer/PresentationSource.h").read_text())
    header, screens = ((RECORDER / f"NavigationList.{kind}").read_text() for kind in ("h", "cpp"))
    (work / "list.inc").write_text(
        header[header.index("class NavigationList :"):header.rindex("#endif")] +
        screens[screens.index("NavigationList::NavigationList("):screens.rindex("#endif")])
    popup = (COMPONENTS / "PopupPresentation.cpp").read_text()
    (work / "popup.inc").write_text(popup[popup.index("extern \"C\" bool xp_screen_redraw("):popup.rindex("#endif")])
    (work / "leaves.inc").write_text(definition(
        (ROOT / "src/activities/reader/RustEpubResources.cpp").read_text(), 'extern "C" void xp_native_source_publish('))
    listing = (RECORDER / "ListBandPresentation.h").read_text()
    (work / "receipt.inc").write_text("#include \"world.inc\"\nstruct Shipping {\n" + "\n".join(
        definition(listing, name) + ";" for name in ("struct Popup {", "struct Receipt {")) + "\n};\n")
    # The renderer, popup and list world of the kept screens.
    (work / "world.inc").write_text((HERE.parent / "kept/Harness.h").read_text())
    obj = work / "Screens.o"
    subprocess.run([sys.executable, ROOT / "test/host_cxx.py", os.environ.get("CXX", "c++"), "-std=c++20", "-O1", "-Wall", "-Wextra", "-Wno-unused-parameter",
                    "-Wno-unused-function", "-Wno-unused-variable", "-fsanitize=address,undefined",
                    "-DFREEINK_DEVICE_X3=1", "-DFREEINK_DRIVER_UC8253_X3=1", "-DCONFIG_IDF_TARGET_ESP32C3=1",
                    "-I", work, "-I", HERE, "-I", ROOT / "lib/GfxRenderer", "-I", ROOT / "lib/Memory",
                    "-I", ROOT / "rust/crates/xp-ffi/include", "-c", HERE / "Screens.cpp", "-pthread",
                    "-o", obj], cwd=work, check=True)
    return obj


def build(work, obj, fault=None):
    text = {name: path.read_text() for name, path in MODULES.items()}
    if fault:
        text[fault[0]] = replace_once(text[fault[0]], *fault[1:])
    for name, module in text.items():
        (work / f"{name}.rs").write_text(module)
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
    subprocess.run([os.environ.get("CXX", "c++"), "-fsanitize=address,undefined", obj, archive, "-ldl",
                    "-pthread", "-o", exe], check=True)
    return subprocess.run([exe], capture_output=True, encoding="utf-8", timeout=60)


if __name__ == "__main__":
    with TemporaryDirectory(dir=Path.cwd()) as directory:
        obj = native_object(Path(directory))
        result = build(Path(directory), obj)
        if result.returncode:
            raise SystemExit(result.stdout + result.stderr)
        print(result.stdout, end="")
        if "--faults" in sys.argv[1:]:
            def reject(index):
                copy = Path(directory) / str(index)
                copy.mkdir()
                return build(copy, obj, FAULTS[index][1:]).returncode

            with ThreadPoolExecutor(4) as pool:
                for fault, code in zip(FAULTS, pool.map(reject, range(len(FAULTS)))):
                    assert code, f"accepted: {fault[0]}"
                    print(f"Rejected: {fault[0]}")
