"""Check that a screen ends its shown picture before its record goes.

The renderer functions, `xp_native_menu_forget` and the function with which each screen ends its picture
are the shipping text. A record in freed memory that is still the shown source crashes the next popup.
With --faults, also check that the former bodies fail, and that an address without the type of
its record does not compile. The source check reads every Rust file.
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
SCENE = APP / "scene/shown_list.rs"
SCREENS = {
    "wifi": (APP / "wifi.rs", "fn forget_presented(&self, slot: *mut c_void) {"),
    "transfer": (APP / "transfer/paint.rs", "pub(super) fn forget(_owner: &Transfer) {"),
    "details": (APP / "catalog/details/page/replay.rs", "pub(super) unsafe fn forget(record: *mut Record) {"),
    "home": (APP / "home/bands.rs", "pub(super) fn forget(home: &Home) {"),
}
FAULTS = (
    ("a Wi-Fi list of the direct source", "wifi", "super::scene::shown_list::withdraw(slot.cast::<replay::Shown>());",
     "unsafe { super::scene::list::xp_native_source_forget(slot) };"),
    ("a Transfer page of the direct source", "transfer",
     "scene::shown_list::withdraw(unsafe { ptr::addr_of!((*_owner.frame.get()).shown) })",
     "unsafe { scene::list::xp_native_source_forget(ptr::addr_of_mut!((*_owner.frame.get()).shown).cast()) }"),
    ("details of the direct source", "details", "shown_list::withdraw(record);",
     "crate::app::scene::list::xp_native_source_forget(record.cast());"),
    ("Home of the direct source", "home", "crate::app::scene::shown_list::withdraw(home.receipt.get());",
     "unsafe { crate::app::scene::list::xp_native_source_forget(ptr::from_ref(home).cast_mut().cast()) };"),
    ("a record with an empty extent", "scene", "(this.cast(), core::mem::size_of::<Self>())", "(this.cast(), 0)"),
    ("a range of no commands", "scene", "bytes.div_ceil(size_of::<Command>())", "0"),
)
# The compiler rejects these: an address without the type of its record.
UNTYPED = (
    ("the address of a Wi-Fi record", "wifi", "slot.cast::<replay::Shown>()", "slot"),
    ("the owner of the Home record", "home", "home.receipt.get()", "home"),
)
# The types with their own extent, by file. Any other record starts with its source.
EXTENTS = {
    "scene/shown_list.rs": ["$record", "MaybeUninit<R>", "[Command]", "[Command; N]"],
    "scene/list_host.rs": ["xp_ui::settings::root::Commands<NativeMemory>"],
}

# xp_native_source_forget only knows the renderer's own source, which xp_native_replay_publish sets. Each
# file that calls it has the file that publishes the same owner. Any other screen publishes its record by
# address and needs shown_list::withdraw.
DIRECT = {
    "epub/children/definition_owned.rs": "epub/children/publication_physical.rs",
    "epub/children/publication_physical.rs": "epub/children/publication_physical.rs",
    "epub/children/selection_owned.rs": "epub/children/publication_physical.rs",
    "epub/render/pages.rs": "epub/render/actions.rs",
    "epub/xtc/page.rs": "epub/xtc/physical.rs",
    "viewer/device/bands.rs": "viewer/device/bands.rs",
}
BY_ADDRESS = re.compile(r"\bMemo::finish\(|\bxp_native_source_publish\((?!ptr::null\(\)|source: )|"
                        r"\bshown_list::(?:open|show|install)\(")
# A blank viewer page is static, so nothing has to end it.
STATIC = "xp_native_source_publish(ptr::from_ref(&WHITE).cast())"


def reviewed(files):
    """Every call that ends a shown picture can match its record."""
    for name, code in files.items():
        code = re.sub(r"//[^\n]*", "", code)
        if "xp_native_menu_forget" in code and name != "scene/shown_list.rs":
            raise ValueError(f"{name}: only shown_list::withdraw may name the range of a record")
        types = re.findall(r"\bRecord for ([^{]+?) \{", code)
        if types != EXTENTS.get(name, []):
            raise ValueError(f"{name}: review the extent of {types}")
        if re.search(r"\(this\.cast\(\), 0\)|xp_native_menu_forget\([^;]*, 0\)", code):
            raise ValueError(f"{name}: a range of 0 commands holds no record")
        if re.search(r"(?<!fn )\bxp_native_source_forget\(", code):
            if name not in DIRECT:
                raise ValueError(f"{name}: xp_native_source_forget does not know a record that is published by address")
            publisher = re.sub(r"//[^\n]*", "", files[DIRECT[name]])
            if not re.search(r"(?<!fn )\bxp_native_replay_publish\(", publisher):
                raise ValueError(f"{DIRECT[name]}: the direct source of {name} is not published here")
            if BY_ADDRESS.search(code.replace(STATIC, "")):
                raise ValueError(f"{name}: a record that is published by address needs shown_list::withdraw")


def shipping():
    return {path.relative_to(APP).as_posix(): path.read_text() for path in APP.rglob("*.rs")}


def source_check():
    files = shipping()
    reviewed(files)
    seeds = [(name, files[path.relative_to(APP).as_posix()], old, new, path.relative_to(APP).as_posix())
             for name, screen, old, new in FAULTS for path in [SCREENS.get(screen, (SCENE,))[0]]]
    seeds += [
        ("a key by hand", files["epub/children/qr.rs"], "crate::app::scene::shown_list::withdraw(record);",
         "xp_native_menu_forget(record.cast(), 1);", "epub/children/qr.rs"),
        ("a new kind of extent", files["epub/children/qr.rs"], "shown_list::starts_with_source!(Shown: slot);",
         "unsafe impl shown_list::Record for Shown { }", "epub/children/qr.rs"),
        ("a new list record", files["settings/section/paint.rs"], "scene::shown_list::withdraw(self.commands.get());",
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


def build(work, fault=None, untyped=False):
    text = {name: attributes(definition(path.read_text(), start)) for name, (path, start) in SCREENS.items()}
    scene = SCENE.read_text()
    text["scene"] = scene[scene.index("/// The record of a shown picture, or the storage"):scene.index("/// What the leaves of one screen read.")]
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
                    "-o", work / "probe.a"], cwd=ROOT / "rust", check=True, capture_output=untyped)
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
            for name, *fault in UNTYPED:
                try:
                    build(Path(directory), fault, untyped=True)
                except subprocess.CalledProcessError as error:
                    assert b"shown_list::Record` is not satisfied" in error.stderr, error.stderr.decode()
                    print(f"Does not compile: {name}")
                else:
                    raise SystemExit(f"accepted: {name}")
