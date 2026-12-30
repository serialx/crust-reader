"""Check the popup layers and the steps of the Rust list frame.

layers.rs and saved.rs are the shipping texts. The first runs against the native
list methods, the second against the native dialog. frame.rs runs the shipping
device frame and recorder with doubles for fonts, plans, heap and panel.
"""
from concurrent.futures import ThreadPoolExecutor
from difflib import unified_diff
import importlib.util
import os
from pathlib import Path
import re
import subprocess
import sys
from tempfile import TemporaryDirectory

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[2]
SRC = ROOT / "rust/crates/xp-ffi/src"
LIST = SRC / "app/scene/list"
SDK = ROOT / "freeink-sdk/libs/ui/FreeInkUI"
sys.path.insert(0, str(ROOT / "test/reader_lifecycle"))
from test_popup_resource import definition, replace_once

CXX = [os.environ.get("CXX", "c++"), "-std=c++20", "-UNDEBUG", "-DFREEINK_DEVICE_X3=1", "-DFREEINK_DEVICE_X4=1",
       "-DCONFIG_IDF_TARGET_ESP32C3=1", "-DFREEINK_BAND_ONLY=1"]
RUSTC = ["rustc", "--edition=2021", "-Cdebug-assertions=on"]
# The page below, the progress window and the cover of Home stay native.
OUTSIDE = {"clear", "bar", "window", "outside"}


def load(name):
    spec = importlib.util.spec_from_file_location(name, HERE.parent / name / "check.py")
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


def run(*command, **options):
    return subprocess.run(command, check=True, **options)


def loans(work):
    lib = work / "libloans.a"
    run(*RUSTC, "--cfg", "x3", "--crate-type=staticlib", "-Cpanic=abort", HERE.parent / "h4/probe.rs", "-o", lib)
    return lib


def same(name, expected, actual):
    if expected != actual:
        raise SystemExit("".join(unified_diff(expected.splitlines(True), actual.splitlines(True), name, "Rust")))


def layers_native(work, lib):
    h8 = load("h8")
    h8.extract(work, h8.SRC)
    exe = work / "native"
    run(sys.executable, ROOT / "test/host_cxx.py", *CXX, "-I", work, "-I", h8.HERE, "-I", h8.SRC, "-I", h8.SRC.parent, "-I", ROOT / "src/components", "-I", ROOT / "lib/GfxRenderer",
        "-I", ROOT / "lib/Memory", "-I", ROOT / "rust/crates/xp-ffi/include", h8.HERE / "Reference.cpp", lib,
        "-ldl", "-pthread", "-o", exe, cwd=work)
    cases = "".join(line for line in (h8.HERE / "cases.txt").read_text().splitlines(True)
                    if line.split()[0] not in OUTSIDE)
    assert len(cases.splitlines()) > 100
    return cases, run(exe, input=cases, text=True, capture_output=True, timeout=30).stdout


def layers(work, reference, change=None):
    text = (LIST / "layers.rs").read_text()
    if change:
        text = replace_once(text, *change)
    (work / "app").mkdir()
    (work / "app/layers.rs").write_text(text + '\n#[path = "host.rs"]\npub mod host;\n')
    (work / "app/host.rs").write_text((HERE / "layers.rs").read_text())
    (work / "main.rs").write_text("""#![allow(dead_code)]
mod app {
    pub mod stable_owner {
        pub unsafe fn allocate<T>(initialize: impl FnOnce(*mut T)) -> Option<Box<T>> {
            if super::layers::host::array(size_of::<T>()) {
                return None;
            }
            let mut slot = Box::<T>::new_uninit();
            initialize(slot.as_mut_ptr());
            Some(slot.assume_init())
        }
    }
    pub mod layers;
}
fn main() {
    app::layers::host::run()
}
""")
    exe = work / "layers"
    run(*RUSTC, work / "main.rs", "-o", exe, capture_output=bool(change))
    cases, expected = reference
    actual = run(exe, input=cases, text=True, capture_output=True, timeout=30).stdout
    if change and actual != expected:
        raise subprocess.CalledProcessError(1, (exe,))
    same("ListBandPresentation", expected, actual)
    print(run(exe, "own", text=True, capture_output=bool(change) or None, timeout=30).stdout or "", end="")
    return len(expected.splitlines())


def saved_native(work):
    # These inputs never include saved.rs, the only file the dialog faults edit.
    load("h7").extract(work)
    access = (ROOT / "src/activities/reader/RustEpubResources.cpp").read_text()
    (work / "access.inc").write_text("#define FREEINK_UC8253_RESIDENT_ONLY 1\n" + "\n".join(
        definition(access, anchor) for anchor in (
            "static int32_t current(const OptionPopup*", "static int32_t start(const Source*",
            "static int32_t open(const Source*", "static XpAppText hit(const Source*",
            "static const char* borrow(", "static int32_t viewport(")))
    popup = (HERE.parent / "reference/recorder/components/OptionPopup.h").read_text()
    copy = popup[popup.index("class SavedOptionDialog;"):]
    copy = copy[:copy.index("#endif")].replace("SavedOptionDialog", "RustCopy")
    (work / "copy.inc").write_text(replace_once(replace_once(
        copy, "free(storage);", "p33_release(0, static_cast<uint8_t*>(storage));"),
        "free(copy);", "p33_release(0, static_cast<uint8_t*>(copy));"))
    objects = []
    for cpp in (HERE / "Saved.cpp", SDK / "src/FreeInkUI.cpp"):
        obj = work / cpp.with_suffix(".o").name
        run(sys.executable, ROOT / "test/host_cxx.py", *CXX, "-O1", "-I", work, "-I", ROOT / "lib/Memory",
            "-I", SDK / "include", "-I", ROOT / "rust/crates/xp-ffi/include", "-pthread", "-c", cpp, "-o", obj, cwd=work)
        objects.append(obj)
    return objects


def saved(work, objects, change=None):
    """Paint widgets and copies with the shipping saved.rs and text_fit.rs."""
    options = (SRC / "app/epub/option_popup.rs").read_text()
    # text_fit needs app-test, but the widget uses the shipping window contract.
    options = options.replace('feature = "app-test"', 'feature = "legacy-widget"')
    # The doubles stand for the C3 build, so its conditions fall away.
    source = [re.sub(r"#\[cfg\(all\(.*?\)\)\]\n", "", definition(options, anchor), flags=re.S)
              for anchor in ("struct Source {", "impl Source {")]
    (work / "app/option_popup").mkdir(parents=True)
    (work / "app/option_popup/source.rs").write_text("#[repr(C)]\npub " + "\n".join(source) + "\n")
    main = (HERE / "saved.rs").read_text()
    # A module inside `mod app` looks for its file in the directory `app`.
    for file, at in ((SRC / "app/epub/option_popup/saved.rs", "app/option_popup"), (SRC / "app/text_fit.rs", "app"),
                     (ROOT / "rust/crates/xp-ui/src/scene.rs", "xp_ui"), (ROOT / "rust/crates/xp-core/src/utf8.rs", "xp_core")):
        text = file.read_text()
        if file.stem == "utf8":
            text = definition(text, "pub fn fitting_prefix(")
        if change and at == "app/option_popup":
            text = replace_once(text, *change)
        (work / at).mkdir(parents=True, exist_ok=True)
        (work / at / file.name).write_text(re.sub(r"(?<![:\w])(xp_ui|xp_core)::", r"crate::\1::", text))
    (work / "main.rs").write_text(main)
    lib, exe = work / "libsaved.a", work / "saved"
    run(*RUSTC, "--cfg", 'feature="app-test"', "--crate-type=staticlib", "-Cpanic=abort", work / "main.rs", "-o", lib,
        capture_output=bool(change))
    run(*CXX, "-O1", *objects, lib, "-ldl", "-pthread", "-o", exe)
    run(exe, stdout=subprocess.DEVNULL if change else None, timeout=60)


def stage_frame(work, change=None):
    """Run the shipping layered.rs with doubles. The host pointers need larger blocks."""
    shipping = {name: (LIST / name).read_text() for name in ("layered.rs", "leaves.rs", "sleep_copy.rs")}
    if change:
        name = next(name for name, text in shipping.items() if change[0] in text)
        shipping[name] = replace_once(shipping[name], *change)
    # Supply one active kerning table in place of the device font registry.
    guard = '#[cfg(feature = "sd-font-catalog")]'
    assert shipping["sleep_copy.rs"].count(guard) == 2
    copy = shipping["sleep_copy.rs"].replace(guard, "")
    shipping["sleep_copy.rs"] = replace_once(copy, """let fonts = target().fonts;
        let tables =
            super::record::menu_tables(crate::font_sd::control(fonts), &(*fonts).builtin_ui);""",
                                            "let tables = 1;")
    # Reject a borrowed RAM text before its owner leaves, even in a mutation.
    copy = replace_once(shipping["sleep_copy.rs"], "ptr::copy_nonoverlapping(text.data, at, text.len);",
                        "let original = text.data; ptr::copy_nonoverlapping(original, at, text.len);")
    shipping["sleep_copy.rs"] = replace_once(copy, "at = at.add(text.len + 1);",
                                              "assert_ne!(text.data, original); at = at.add(text.len + 1);")
    # The copy cannot keep a pointer into the caller's title cut. Check it before use.
    draw = "header(plan, command, clip, h, sample, Source::List)"
    shipping["leaves.rs"] = replace_once(shipping["leaves.rs"], draw, "{ assert!(h.cut.is_null()); " + draw + " }")
    # Stub the icon sink directly in this crate. The pixel suite checks the C++ target.
    # Replay drives a synthetic font provider and a transcript sink.
    start = shipping["leaves.rs"].index("// The render lock pins the native facts")
    end = shipping["leaves.rs"].index("/// Record one leaf", start)
    fake = (HERE.parents[1] / "text_golden/draw_inputs/header_j5j.rs.txt").read_text()
    shipping["leaves.rs"] = shipping["leaves.rs"][:start] + 'extern "C" {\n' + fake + '}\n' + shipping["leaves.rs"][end:]
    actions = re.search(r"    pub\(in crate::app\) fn xp_native_header_actions\([^)]+\);", shipping["leaves.rs"])[0]
    shipping["leaves.rs"] = replace_once(shipping["leaves.rs"], actions, "") + "\nuse crate::native::xp_native_header_actions;\n"
    text = shipping["layered.rs"]
    for name, value in (("FRAME_BYTES", 248), ("FROZEN_BYTES", 76)):
        text = replace_once(text, f"const {name}: usize = {value};", f"const {name}: usize = 1024;")
    at = work / "app/scene/list"
    at.mkdir(parents=True)
    (at / "layered.rs").write_text(re.sub(r"(?<![:\w])(xp_ui|xp_core)::", r"crate::\1::", text))
    (at / "layers.rs").write_text((LIST / "layers.rs").read_text())
    rename = lambda text: re.sub(r"(?<![:\w])(xp_ui|xp_core)::", r"crate::\1::", text)
    for name in ("leaves.rs", "sleep_copy.rs"):
        (at / name).write_text(rename(shipping[name]))
    (work / "xp_ui").mkdir()
    ui = ROOT / "rust/crates/xp-ui/src"
    for name in ("scene.rs", "header.rs", "header", "theme.rs", "network/wifi_resources"):
        dst = work / "xp_ui" / name
        dst.parent.mkdir(exist_ok=True)
        dst.symlink_to(ui / name)
    (at / "progress.rs").write_text(re.sub(r"(?<![:\w])(xp_ui|xp_core)::", r"crate::\1::", (LIST / "progress.rs").read_text()))
    displayed = (SRC / "app/epub/children/displayed.rs").read_text()
    header = definition(displayed, 'unsafe extern "C" fn xp_library_header_leaf(')
    (at / "tests.rs").write_text((HERE / "frame_tests.rs").read_text() + "\n" + header)
    (work / "display_source.rs").write_text((SRC / "display/source.rs").read_text())
    (work / "main.rs").write_text((HERE / "frame.rs").read_text())


def frame(work, change=None):
    stage_frame(work, change)
    exe = work / "frame"
    run(*RUSTC, work / "main.rs", "-o", exe, capture_output=bool(change))
    run(exe, capture_output=bool(change), timeout=30)


def progress_native(work):
    """Compare the progress window with the last native ProgressWindow.h and GfxRenderer::alignedWindow."""
    gfx = (ROOT / "lib/GfxRenderer/GfxRenderer.cpp").read_text()
    header = (ROOT / "lib/GfxRenderer/GfxRenderer.h").read_text()
    (work / "window.inc").write_text(
        definition(header, "struct AlignedMemRect {") + ";\n"
        + definition(gfx, "static inline void rotateCoordinates(").replace("const GfxRenderer::Orientation", "const Orientation")
        .replace("GfxRenderer::", "") + "\n"
        + definition(gfx, "static AlignedMemRect screenRectToAlignedMemRect(").replace("GfxRenderer::", "") + "\n")
    native = work / "native"
    run(sys.executable, ROOT / "test/host_cxx.py", *CXX, "-I", work,
        "-I", HERE.parent / "reference/recorder/components", HERE / "Progress.cpp", "-o", native, cwd=work)
    return run(native, text=True, capture_output=True, timeout=60).stdout


def progress(work, expected, change=None):
    text = (LIST / "progress.rs").read_text()
    if change:
        text = replace_once(text, *change)
    (work / "progress.rs").write_text(re.sub(r"(?<![:\w])(xp_ui|xp_core)::", r"crate::\1::", text))
    (work / "main.rs").write_text((HERE / "progress.rs").read_text())
    exe = work / "progress"
    run(*RUSTC, work / "main.rs", "-o", exe, capture_output=bool(change))
    actual = run(exe, text=True, capture_output=True, timeout=60).stdout
    if change and actual != expected:
        raise subprocess.CalledProcessError(1, (exe,))
    same("ProgressWindow", expected, actual)
    return len(expected.splitlines())


def fonts():
    """The recorder names a font of the C++ headers by its value."""
    value = re.search(r"#define SMALL_FONT_ID \((-?\d+)\)", (ROOT / "lib/EpdFont/BuiltinFontIds.h").read_text())[1]
    assert f"const SMALL_FONT: i32 = {value};" in (LIST / "record.rs").read_text(), "SMALL_FONT_ID differs"


FRAME_FAULTS = (
    ("a late sample with the signature of the old one", "self.owner.as_mut().frame.renew()", "true"),
    ("a sleep copy with a live caption", "        } => [label, trailing],\n", "        } => return Some(block),\n"),
    ("a refused frame that is no memory error", "allocate(|_: *mut MaybeUninit<Self>| {}).ok_or(Refusal::Memory)",
     "allocate(|_: *mut MaybeUninit<Self>| {}).ok_or(Refusal::Display)"),
    ("a refused strip that is no memory error", "Strip::new().ok_or(Refusal::Memory)", "Strip::new().ok_or(Refusal::Stale)"),
    ("a refused frozen owner that is no memory error", "allocate(|_: *mut MaybeUninit<Frozen>| {}).ok_or(Refusal::Memory)",
     "allocate(|_: *mut MaybeUninit<Frozen>| {}).ok_or(Refusal::Request)"),
    ("a panel that keeps a released source", "        let refused = visitor.refused;\n        self.0.frame.detach();",
     "        let refused = visitor.refused;"),
    ("an unchecked list", "    owner.frame.recognize(receipt, signature)?;\n", ""),
    ("a published label in RAM", "if lasting && !source.is_null()", "if !source.is_null()"),
    ("a moved font table", "if record::generation(self.fonts) != self.generation {", "if false {"),
    ("a refused band that stays open", "        freeink_x3_abandon_band();\n", ""),
    ("a list that stays on the panel without a refresh", "            self.owner.as_mut().frame.detach();\n", ""),
    ("a full window for a list that has none", "(screen != PAGE_WINDOW).then_some(&**plan)", "Some(&**plan)"),
    ("popups of Home with a window", "window != Window::ListOnly", "true"),
    ("a page below that is not in the pixels", "ptr::copy_nonoverlapping(pixels, out, rows * BandGeometry::current().stride);", ""),
    ("a page below that costs no budget", ".checked_sub(below)", ".checked_sub(0)"),
    ("a page below that is always prepared", "if frozen.all_prepared() {", "if true {"),
    ("an unknown status that is read twice", "*reading = status(sample);", "*reading = status(&mut None);"),
    ("a mask with the clip of its box", "let clip = if scene_clip {", "let clip = if false {"),
    ("a sleep copy in the present orientation", "turn(copy.orientation);", ""),
    ("a sleep copy that stays turned", "    turn(current);\n", ""),
    ("a Library header recorded as shapes in sleep", "let record = library;",
     "let record = matches!(source, Source::Library(..));"),
    ("a sleep copy that records twice", "if copy.pixels.is_some() {", "if false {"),
    ("a sleep copy that keeps its pixels", "        copy.drop_pixels();", ""),
    ("a book face released before artwork", "_first == First::ReaderPreview", "false"),
    ("a reader copy dropped on first release", "if !core::mem::take(&mut copy.keep_for_artwork)", "if true"),
    ("a reader copy kept on second release", "core::mem::take(&mut copy.keep_for_artwork)", "copy.keep_for_artwork"),
    ("a Files or Library copy marked for retention", "_first == First::Reader {", "_first != First::Later {"),
    ("a sleep copy with live texts", "text.data = at;", ""),
    ("a sleep copy with the live title cut", "h.cut = ptr::null_mut();", ""),
    ("a sleep copy that records too early", "first != First::Later && !", "!"),
    ("a sleep copy that promises pixels it cannot repeat", "if repeat { &REPEAT }", "if true { &REPEAT }"),
    ("a popup window with the list history", "screen == LIST_WINDOW", "screen != LIST_WINDOW"),
    ("settings glyphs that a choice drops", "Underlay::Settings => matches!(entry, Entry::Options(..))",
     "Underlay::Settings => false"),
)
SAVED_FAULTS = (
    ("a caption of three lines", "&mut cmd, caption, 2)", "&mut cmd, caption, 3)"),
    ("a line at the left edge", "cmd.rect.x = left + (cmd.rect.w - width).max(0) / 2;", ""),
    ("a lost ellipsis", "index == limit && !next.is_empty()", "false"),
    ("a split code point", "while n > 0 && buffer[n] & 0xc0 == 0x80 {", "while false {"),
    ("a selection below the first row", "index, index == selection,", "index, index == selection - first,"),
    ("a bar without its offset", "track.y + offset as i16", "track.y"),
    ("a border that is always drawn", "if l.popup_border != 0 {", "{"),
    ("a refused window", "first > count - visible", "first >= count - visible"),
    ("a copy of the wrong rows", "_ => (first + i as i32) as u32 - 1", "_ => i as u32 - 1"),
    ("a subject that is the body", "1 | 2 => i as u32 - 1", "1 | 2 => 2 - i as u32"),
    ("a copy without an end", "    let mut at = allocate(bytes);", "    let mut at = allocate(bytes - 1);"),
    ("a lost block after a refusal", "        release(copy);\n        return ptr::null_mut();", "        return ptr::null_mut();"),
    ("a pressed row like a selected one", "state == 2 || (state == 1 && radius > 0)", "state != 0 && radius > 0"),
)
LAYER_FAULTS = (
    ("viewer growth forgot the old array", "below + self.bytes() + array_bytes::<P>(index + 1)",
     "below + array_bytes::<P>(index + 1)"),
    ("a dropped upper layer", ".take(self.count.into())", ".take(1)"),
    ("a changed picture that is accepted", "if value != expected {", "if false {"),
    ("a refused array that is no memory error", ".ok_or(Refusal::Memory)?;\n            new.plans[0]",
     ".ok_or(Refusal::Request)?;\n            new.plans[0]"),
    ("a refused copy that is no memory error", "save(widget).ok_or(Refusal::Memory)?", "save(widget).ok_or(Refusal::Changed)?"),
    ("a copy that nobody owns", "_saved: saved,", "_saved: { drop(saved); [None, None] },"),
    ("a full budget that is no memory error", "> BUDGET {\n                return Err(Refusal::Memory);",
     "> BUDGET {\n                return Err(Refusal::Display);"),
    ("a short recording that blames the source", "return Err(if self.partial ||", "return Err(if"),
    ("a short picture that blames the source", "self.partial || receipt.partial {", "self.partial {"),
    ("a short popup that is forgotten", "receipt.partial |= self.partial;", ""),
    ("a receipt after a partial transfer", "if !self.completed() || !lasting {", "if !lasting {"),
    ("a kept label in RAM", "if !self.completed() || !lasting {", "if !self.completed() {"),
    ("a wire that keeps the polarity of the picture", "if self.wire_inverted {\n            invert(dest, bytes);\n        }\n        self.meter.calls += 1;",
     "self.meter.calls += 1;"),
    ("a digest of the wire", "if !self.meter.operations {\n                self.meter.digest =",
     "if !self.meter.operations {\n                if self.wire_inverted { invert(dest, bytes) };\n                self.meter.digest ="),
    ("a second layer for the same widget", "(same.unwrap_or(count), Entry", "(count, Entry"),
    ("a bar that runs backwards", "|| value < old", ""),
    ("unchecked popups below a new one", "self.restore(receipt, publish)?;\n            }\n        }\n        self.capture(",
     "self.restore(receipt, false)?;\n            }\n        }\n        self.capture("),
)


PROGRESS_FAULTS = (
    ("a window that is not whole bytes", "+ 8) & !7)", "+ 1))"),
    ("a changed column right of the window", "hash = mix(hash, &row[right..]);", ""),
    ("a window without its place", "for value in [self.x, self.y, self.w, self.h]", "for value in [self.w, self.h]"),
    ("a first strip that is not the last paint", ".step_by(ROWS).rev()", ".step_by(ROWS)"),
)


def main():
    with TemporaryDirectory(dir=Path.cwd()) as directory, ThreadPoolExecutor(6) as pool:
        work = Path(directory)
        lib = loans(work)
        reference = layers_native(work, lib)
        print(f"Matched {layers(work, reference)} steps with the native list")
        objects = saved_native(work)
        saved(work, objects)
        (work / "frame").mkdir()
        frame(work / "frame")
        (work / "progress").mkdir()
        windows = progress_native(work / "progress")
        print(f"Matched {progress(work / 'progress', windows)} progress windows with the native text")
        fonts()
        if "--faults" not in sys.argv[1:]:
            return

        def reject(job):
            index, (function, (name, *change)) = job
            copy = work / f"fault{index}"
            copy.mkdir()
            try:
                function(copy, change)
            except subprocess.CalledProcessError as error:
                # A probe that does not compile proves nothing.
                return name, error.cmd[0] != "rustc"
            return name, False

        jobs = [(lambda copy, change: layers(copy, reference, change), fault) for fault in LAYER_FAULTS]
        jobs += [(lambda copy, change: saved(copy, objects, change), fault) for fault in SAVED_FAULTS]
        jobs += [(frame, fault) for fault in FRAME_FAULTS]
        jobs += [(lambda copy, change: progress(copy, windows, change), fault) for fault in PROGRESS_FAULTS]
        results = list(pool.map(reject, enumerate(jobs)))
        for name, rejected in results:
            print("Rejected:" if rejected else "ACCEPTED:", name)
        if not all(rejected for _, rejected in results):
            raise SystemExit(1)


if __name__ == "__main__":
    main()
