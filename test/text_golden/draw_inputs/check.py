"""Compare the J5G drawing callbacks and their physical reads with the current ones."""
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile

here = Path(__file__).resolve().parent
tests = here.parents[1]
root = tests.parent
sys.path[:0] = [str(tests), str(tests / "reader_lifecycle")]
from rust_host import cxx_command, rustc_cxx_link_args
from theme_oracle import theme
from test_popup_resource import definition, native_leaf


def native():
    activities = root / "src/activities"
    components = root / "src/components"
    app = (activities / "RustAppResources.cpp").read_text()
    child = (activities / "reader/RustReaderDrawing.cpp").read_text()
    lookup = (activities / "reader/RustReaderLookup.cpp").read_text()
    keyboard = (activities / "util/KeyboardEntryActivity.cpp").read_text()
    library = (activities / "library/LibraryPhysical.cpp").read_text()
    transfer = (components / "TransferPresentation.cpp").read_text()
    preview = (components / "StatusPreviewBands.cpp").read_text()
    leaves = (components / "ListLeaves.cpp").read_text()
    return "\n\n".join([
        definition(child, "void sampleUtilityFacts("),
        definition(child, "void sampleReaderChildTheme("),
        *["auto " + name + " = " + native_leaf(app, name) + ";"
          for name in ("theme_snapshot", "language", "popup_facts")],
        definition(app, "static void sampleButtonHints("),
        definition(lookup, "void popupLayout("),
        "struct KeyboardEntryActivity { static XpUiKeyboardViewLayout viewLayout(); };",
        definition(keyboard, "XpUiKeyboardViewLayout KeyboardEntryActivity::viewLayout("),
        definition(keyboard, "void xp_keyboard_snapshot("),
        definition(keyboard, "bool xp_keyboard_rounded("),
        definition(keyboard, "int16_t xp_keyboard_sides("),
        definition(library, "static int bottomCornerClearance("),
        "auto refresh = " + definition(library, "[](int16_t height)") + ";",
        "auto tabs = " + definition(library, "[](XpUiLibraryLayout* out)") + ";",
        "auto counter = " + definition(library, "[](char* out, const char* format") + ";",
        definition(transfer, "uint8_t xp_transfer_layout("),
        definition(preview, "int32_t xp_native_preview_hints("),
        definition(preview, "void xp_native_preview_sample("),
        definition(leaves, "uint8_t xp_native_list_style("),
        definition(leaves, "void xp_native_list_status("),
        'extern "C" void xp_native_list_map_labels(const char**);',
    ])


def physical():
    # Both paths read the same board and renderer. Only the parent permutes in C++.
    base = theme("BaseTheme.h")
    ui = (root / "src/components/UITheme.cpp").read_text()
    buttons = (root / "src/MappedInputManager.cpp").read_text()
    metrics = [definition(base, "struct " + name + " {") + ";"
               for name in ("Rect", "HeaderSample", "ThemeMetrics")]
    for name, file in [("Base", "BaseTheme.h"), ("Lyra", "lyra/LyraTheme.h"),
                       ("Lyra3Covers", "lyra/Lyra3CoversTheme.h"),
                       ("RoundedRaff", "roundedraff/RoundedRaffTheme.h")]:
        metrics.append(definition(theme(file), "namespace " + name + "Metrics {"))
    board = [definition(ui, "Rect UITheme::" + name + "(")
             for name in ("getContentArea", "getScreenSafeArea")]
    if "installed_theme::guides" in board[1]:
        installed = (root / "src/components/themes/Installed.h").read_text()
        metrics.append(definition(installed, "namespace installed_theme {"))
    board += [definition(buttons, sig) for sig in (
        "bool MappedInputManager::isNavDirectionSwapped(",
        "MappedInputManager::Labels MappedInputManager::mapLabels(",
        "MappedInputManager::Labels MappedInputManager::mapFrontLabels(",
        "std::array<uint8_t, 4> MappedInputManager::frontButtonsInPhysicalOrder(")]
    board += [definition(buttons, "struct ButtonLayout {") + ";",
              definition(buttons, 'extern "C" ButtonLayout xp_native_button_layout('),
              definition(buttons, 'extern "C" uint32_t xp_native_front_order(')]
    return "\n".join(metrics), "\n".join(board)


def run():
    with tempfile.TemporaryDirectory() as directory:
        out = Path(directory)
        metrics, board = physical()
        (out / "metrics.inc").write_text(metrics)
        (out / "board.inc").write_text(board)
        (out / "live.inc").write_text(native())
        subprocess.run([*cxx_command(), "-std=c++20", "-I" + str(root / "rust/crates/xp-ffi/include"),
                        "-I" + str(root / "src/components"), "-I" + str(out),
                        "-c", here / "Samples.cpp", "-o", out / "samples.o"], check=True)
        shutil.copy(root / "rust/crates/xp-ffi/src/app/buttons.rs", out)
        model = (root / "rust/crates/xp-ui/src/model.rs").read_text()
        (out / "model.rs").write_text(model[model.index("#[repr(C)]"):model.index("pub const CONFIRM")])
        shutil.copy(here / "labels.rs", out)
        obj = out / "samples.o"
        if sys.platform == "darwin":
            links = ["-C", f"link-arg={obj}", "-l", "c++"]
        else:
            links = rustc_cxx_link_args(obj)
        subprocess.run(["rustc", "--edition=2021", "-O", out / "labels.rs", *links,
                        "-o", out / "samples"], check=True)
        subprocess.run([str(out / "samples")], check=True)


if __name__ == "__main__":
    run()
