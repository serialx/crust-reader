"""Check that a screen ends its shown picture before its record goes.

The renderer functions, `xp_native_menu_forget` and the function with which each screen ends its picture
are the shipping text. A record in freed memory that is still the shown source crashes the next popup.
With --faults, also check that the former bodies fail. The source check reads every Rust file.
"""
from pathlib import Path
import re
import subprocess
import sys
from tempfile import TemporaryDirectory

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[2]
sys.path.insert(0, str(ROOT / "test/reader_lifecycle"))
from test_popup_resource import closing_brace, definition, replace_once  # noqa: E402

APP = ROOT / "rust/crates/xp-ffi/src/app"
SCENE = APP / "scene.rs"
SCREENS = {
    "wifi": (APP / "wifi.rs", "fn forget_presented(&self, slot: *mut c_void) {"),
    "transfer": (APP / "transfer/paint.rs", "pub(super) fn forget(_owner: &Transfer) {"),
    "details": (APP / "catalog/details/page/replay.rs", "pub(super) unsafe fn forget(record: *mut Record) {"),
    "home": (APP / "home/bands.rs", "pub(super) fn forget(home: &Home) {"),
}
FAULTS = (
    ("an empty range", "wifi", "super::scene::forget_record(slot);",
     "super::scene::forget_command_source((slot.cast(), 0));"),
    ("a Transfer page of the direct source", "transfer",
     "scene::forget_record(unsafe { ptr::addr_of!((*_owner.frame.get()).shown) }.cast())",
     "unsafe { scene::list::xp_native_source_forget(ptr::addr_of_mut!((*_owner.frame.get()).shown).cast()) }"),
    ("details of the direct source", "details", "crate::app::scene::forget_record(record.cast_const().cast());",
     "crate::app::scene::list::xp_native_source_forget(record.cast());"),
    ("Home of the direct source", "home", "crate::app::scene::forget_record(home.receipt.get().cast_const().cast());",
     "unsafe { crate::app::scene::list::xp_native_source_forget(ptr::from_ref(home).cast_mut().cast()) };"),
    ("a helper with an empty range", "scene", "forget_command_source((record.cast(), 1));",
     "forget_command_source((record.cast(), 0));"),
)

# xp_native_source_forget only knows the renderer's own source, which xp_native_replay_publish sets. Each
# file that calls it has the file that publishes the same owner. Any other screen publishes its record by
# address and needs forget_record.
DIRECT = {
    "epub/children/definition_owned.rs": "epub/children/publication_physical.rs",
    "epub/children/publication_physical.rs": "epub/children/publication_physical.rs",
    "epub/children/selection_owned.rs": "epub/children/publication_physical.rs",
    "epub/render/pages.rs": "epub/render/actions.rs",
    "epub/xtc/page.rs": "epub/xtc/physical.rs",
    "viewer/device/bands.rs": "viewer/device/bands.rs",
}
BY_ADDRESS = re.compile(r"\bMemo::finish\(|\bxp_native_source_publish\((?!ptr::null\(\)|source: )|\bslot::(?:open|show)\(|"
                        r"\bshown_list::install\(")
# A blank viewer page is static, so nothing has to end it.
STATIC = "xp_native_source_publish(ptr::from_ref(&WHITE).cast())"


def arguments(code, start):
    """The text between the parentheses of the call whose name ends at `start`."""
    depth, at = 1, start
    while depth:
        depth += (code[at] == "(") - (code[at] == ")")
        at += 1
    return code[start:at - 1]


def reviewed(files):
    """Every call that ends a shown picture can match its record."""
    for name, code in files.items():
        code = re.sub(r"//[^\n]*", "", code)
        for call in re.finditer(r"(?<!fn )\bforget_command_source\(", code):
            given = arguments(code, call.end()).strip()
            if given.startswith("("):
                count = given[1:-1].rstrip(", \n").rsplit(",", 1)[1].strip()
                if re.fullmatch(r"0(?:_?[ui]\w+)?", count):
                    raise ValueError(f"{name}: a range of 0 commands holds no record")
        if re.search(r"(?<!fn )\bxp_native_source_forget\(", code):
            if name not in DIRECT:
                raise ValueError(f"{name}: xp_native_source_forget does not know a record that is published by address")
            publisher = re.sub(r"//[^\n]*", "", files[DIRECT[name]])
            if not re.search(r"(?<!fn )\bxp_native_replay_publish\(", publisher):
                raise ValueError(f"{DIRECT[name]}: the direct source of {name} is not published here")
            if BY_ADDRESS.search(code.replace(STATIC, "")):
                raise ValueError(f"{name}: a record that is published by address needs forget_record")


def shipping():
    return {path.relative_to(APP).as_posix(): path.read_text() for path in APP.rglob("*.rs")}


def source_check():
    files = shipping()
    reviewed(files)
    seeds = [(name, files[path.relative_to(APP).as_posix()], old, new, path.relative_to(APP).as_posix())
             for name, screen, old, new in FAULTS for path in [SCREENS.get(screen, (SCENE,))[0]]]
    seeds += [
        ("a named empty range", files["epub/children/qr.rs"], "from_ref(layout).cast(), 1)", "from_ref(layout).cast(), 0usize)",
         "epub/children/qr.rs"),
        ("a new list record", files["settings/section/paint.rs"], "scene::forget_command_source((arena.pointer(), arena.capacity().into()));",
         "scene::list::xp_native_source_forget(arena.pointer().cast());", "settings/section/paint.rs"),
        ("a viewer record by address", files["viewer/device/bands.rs"], STATIC,
         "xp_native_source_publish(self.record.get().cast())", "viewer/device/bands.rs"),
    ]
    for name, text, old, new, path in seeds:
        try:
            reviewed(files | {path: replace_once(text, old, new)})
        except ValueError:
            print(f"Source check rejected: {name}")
        else:
            raise SystemExit(f"accepted: {name}")


def attributes(text):
    """Without the conditions of the firmware build."""
    while (at := text.find("#[cfg(")) >= 0:
        text = text[:at] + text[text.index("]", at) + 1:]
    return text


def build(work, fault=None):
    text = {name: attributes(definition(path.read_text(), start)) for name, (path, start) in SCREENS.items()}
    scene = SCENE.read_text()
    text["scene"] = "\n".join(definition(scene, name) for name in (
        "pub(super) fn forget_command_source(", "pub(super) fn forget_record("))
    if fault:
        text[fault[0]] = replace_once(text[fault[0]], *fault[1:])
    probe = (HERE / "probe.rs").read_text()
    for name, body in text.items():
        probe = replace_once(probe, f"/* {name} */", body)
    (work / "probe.rs").write_text(probe)
    gfx = (ROOT / "lib/GfxRenderer/GfxRenderer.h").read_text()
    start = gfx.index("const PresentationSource* presentationSource() const")
    (work / "renderer.inc").write_text(gfx[start:gfx.index("#endif", start)])
    reader = (ROOT / "src/activities/reader/RustEpubResources.cpp").read_text()
    menu = (ROOT / "src/components/MenuPresentation.cpp").read_text()
    lines = [next(line for line in reader.splitlines() if line.startswith(f'extern "C" void {name}('))
             for name in ("xp_native_source_publish", "xp_native_source_forget")]
    (work / "native.inc").write_text("\n".join([*lines, definition(menu, 'extern "C" void xp_native_menu_forget(')]))
    subprocess.run(["rustc", "--edition=2021", "-Awarnings", "--crate-type=staticlib", "-Cpanic=abort", work / "probe.rs",
                    "-o", work / "probe.a"], cwd=ROOT / "rust", check=True)
    subprocess.run(["c++", "-std=c++20", "-DFREEINK_DEVICE_X3=1", "-I", work, "-I", ROOT / "lib/GfxRenderer",
                    "-I", ROOT / "rust/crates/xp-display/include", "-I", ROOT / "rust/crates/xp-ffi/include",
                    HERE / "Withdraw.cpp", work / "probe.a", "-ldl", "-pthread", "-o", work / "probe"], check=True)
    return subprocess.run([work / "probe"], capture_output=bool(fault), timeout=30).returncode


if __name__ == "__main__":
    source_check()
    with TemporaryDirectory() as directory:
        if build(Path(directory)):
            raise SystemExit("a shown record outlives its screen")
        if "--faults" in sys.argv[1:]:
            for name, *fault in FAULTS:
                assert build(Path(directory), fault), f"accepted: {name}"
                print(f"Rejected: {name}")
