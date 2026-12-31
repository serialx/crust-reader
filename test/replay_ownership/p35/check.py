"""Check the records of the Settings, transfer menu, Wi-Fi and Text Settings lists.

The four screen modules and the leaf types are the shipping text. The list frame is a double
that logs each leaf, each loan and each publication. p33 checks the real frame.
With --faults, also check that seeded defects in the shipping text fail.
"""
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path
import re
import subprocess
import sys
from tempfile import TemporaryDirectory

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[2]
sys.path.insert(0, str(ROOT / "test/reader_lifecycle"))
from test_popup_resource import definition, replace_once  # noqa: E402

UI = ROOT / "rust/crates/xp-ui/src"
APP = ROOT / "rust/crates/xp-ffi/src/app"
MODULES = {
    "menu": APP / "startup/replay/menu.rs",
    "painted": APP / "settings/painted/recorded.rs",
    "publication": APP / "scene/list/publication.rs",
    "bank": APP / "scene/list_host/bank.rs",
    "wifi": APP / "wifi/replay.rs",
    "text": APP / "epub/children/text/view/replay.rs",
}
RUSTC = ("rustc", "--edition=2021", "-Awarnings", "-Cdebug-assertions=on", "-Cdebuginfo=1")
FAULTS = (
    ("a menu in too little room", "menu", "count >= SLOTS && ", ""),
    ("a menu away from its commands", "menu", " && commands.wrapping_add(used) == spare", ""),
    ("a title cut of another language", "menu", "        if (*cut).resource != crust_platform::display_storage::translation_key(title.addr()) {", "        if false {"),
    ("a title cut of a short picture", "menu", "        if installed.partial() {", "        if false {"),
    ("a title cut over the record", "menu", "        && count > SLOTS\n", "        && count >= SLOTS\n"),
    ("a menu that loses its status", "menu", "        (*menu).memo.sample = labels.sample.get();\n", ""),
    ("a copy of a covered menu", "menu", "        && xp_native_simple_current(slot)\n", ""),
    ("a menu replay without its status", "menu", "ptr::null_mut(), memo.sample)", "ptr::null_mut(), None)"),
    ("a replay that changes the title cut", "menu", "Labels::new(app, operands, ptr::null_mut(), memo",
     "Labels::new(app, operands, 8 as *mut Command, memo"),
    ("a list record over its commands", "publication", "used + SLOTS <= usize::from(capacity)", "used < usize::from(capacity)"),
    ("a list of another owner", "publication", "        || (*source).owner != owner\n", ""),
    ("a source of another kind", "publication",
     "        || !ptr::fn_addr_eq((*source).replay?, xp_recorded_list_replay as Replay)\n", ""),
    ("a list that maps its labels twice", "painted", "mapped: true", "mapped: false"),
    ("a remapped list with new labels", "publication", "    if !list.remapped() {\n", "    {\n"),
    ("a preview with the first signature", "publication", "preview.sample() && !installed.renew()", "preview.sample() && false"),
    ("a copy that loses the digits", "publication", "    let underlay = if labels.digits() {", "    let underlay = if false {"),
    ("a Wi-Fi record without its texts", "wifi", "recorded: wifi.keep_text(),", "recorded: true,"),
    ("a Wi-Fi replay with live texts", "wifi", "Labels::new(wifi, Some(text), memo.sample)",
     "Labels::new(wifi, None, memo.sample)"),
    ("a live freeze after a refused copy", "wifi", "        return copy(app, wifi, &(*shown).memo, commands, out);",
     "        if copy(app, wifi, &(*shown).memo, commands, out) {\n            return true;\n        }"),
    ("a Wi-Fi copy that records too early", "wifi", "First::Later", "First::Now"),
    ("a covered Wi-Fi list", "wifi", "    if !xp_native_simple_current(shown.cast()) {", "    if false {"),
    ("hits that the record destroys", "text", "    publish_hits(raw.cast());\n    // The model",
     "    // The model"),
    ("a preview of another font", "text", "let labels = Labels::new(owner, saved.font,", "let labels = Labels::new(owner, 0,"),
    ("a list without its preview page", "text", "                Some(preview?)", "                preview"),
    ("a layout with closed font files", "text", "    let _files = record::files();\n    let labels =", "    let labels ="),
)


def source(text):
    """The probe calls the functions from outside of their modules."""
    text = re.sub(r"\bpub\((?:in [\w:]+|super|crate)\)", "pub", text)
    text = text.replace('#[no_mangle]\nunsafe extern "C"', '#[no_mangle]\npub unsafe extern "C"')
    return re.sub(r"(?<![:\w])xp_core::", "crate::xp_core::", text)


def interface(work):
    """The types and handles of xp-ui that the four modules read."""
    text = {name: (UI / name).read_text() for name in (
        "ffi.rs", "settings/settings_ffi.rs", "settings/view.rs", "reader_chrome/runtime.rs", "network/usb_view.rs",
        "network/wifi_physical.rs")}
    c, copy = "#[repr(C)]\n", "#[repr(u8)]\n#[derive(Clone, Copy)]\n"
    handles = lambda name, *names: "\n".join(
        next(line for line in text[name].splitlines() if line.startswith(f"pub const {n}: u32")) for n in names)
    # A record with host pointers takes the place of commands.
    scene = (UI / "scene.rs").read_text()
    at = scene.rindex("#[repr(C)]", 0, scene.index("pub struct Command "))
    (work / "scene.rs").write_text(scene[:at] + "#[repr(C, align(8))]" + scene[at + len("#[repr(C)]"):])
    (work / "xp_ui.rs").write_text(f"""#![allow(dead_code)]
extern crate self as xp_ui;
pub mod scene;
pub mod ffi {{
    use crate::scene::{{Command, Interaction, Rect}};
    use core::ffi::{{c_char, c_void}};
    pub type GlyphTarget = c_void;
    {c}{definition(text["ffi.rs"], "pub struct SceneView {")}
    {c}{definition(text["ffi.rs"], "pub struct Paint {")}
}}
pub mod settings {{
    pub mod settings_ffi {{
        use core::ffi::c_char;
        use super::view::Row;
        use crate::scene::Error;
        {c}{definition(text["settings/settings_ffi.rs"], "pub struct DataRow {")}
        {definition(text["settings/settings_ffi.rs"], "impl DataRow {")}
    }}
    pub mod view {{
        {definition(text["settings/view.rs"], "pub struct Row {")}
        {handles("settings/view.rs", "HEADER", "FOOTER", "PREVIEW")}
    }}
}}
pub mod reader_chrome {{
    pub mod runtime {{
        {definition(text["reader_chrome/runtime.rs"], "pub enum RowSlot {")}
        {definition(text["reader_chrome/runtime.rs"], "impl RowSlot {")}
    }}
}}
pub mod network {{
    pub mod usb_view {{
        {handles("network/usb_view.rs", "HEADER", "FOOTER")}
    }}
    pub mod wifi_physical {{
        use core::ffi::c_char;
        {copy}{definition(text["network/wifi_physical.rs"], "pub enum DrawKind {")}
        {c}{definition(text["network/wifi_physical.rs"], "pub struct PaintData {")}
    }}
}}
""")
    subprocess.run([*RUSTC, "--crate-type=rlib", work / "xp_ui.rs", "-o", work / "libxp_ui.rlib"], check=True,
                   cwd=ROOT / "rust")


def build(work, target, fault=None):
    text = {name: path.read_text() for name, path in MODULES.items()}
    # The probe supplies publication and preview directly, without the board cfg.
    gate = '#[cfg(all(feature = "display-uc8253", crust_shipping))]\n'
    for anchor in ("impl crate::app::scene::list::publication::Labels<'_>", "impl Frozen<'_>"):
        text["bank"] = replace_once(text["bank"], gate + anchor, anchor)
    if fault:
        text[fault[0]] = replace_once(text[fault[0]], *fault[1:])
    # Test the real aligned host tail and the device's two-command admission.
    (work / "display_storage.rs").write_text(
        (ROOT / "rust/crates/crust-platform/src/display_storage.rs").read_text())
    for name, module in text.items():
        (work / f"{name}.rs").write_text(source(module))
    leaves = (APP / "scene/list/leaves.rs").read_text()
    (work / "leaves.rs").write_text(source("\n".join(
        head + definition(leaves, name) for head, name in (
            ("#[derive(Clone, Copy)]\n", "pub(in crate::app) struct Header {"), ("", "impl Header {"),
            ("#[derive(Clone, Copy)]\n", "pub(in crate::app) struct Custom {"),
            ("#[derive(Clone, Copy)]\n", "pub(in crate::app) enum Leaf {"), ("", "impl Leaf {"),
            ("", "pub(super) unsafe fn terminated<")))))
    probe = (HERE / "probe.rs").read_text()
    # Use the real preview packing and unpacking. Layout and record are the two ends of its loan.
    preview = (APP / "epub/option_popup/text_settings.rs").read_text()
    fields = (UI / "text_settings/preview.rs").read_text()
    records = "\n".join("#[derive(Default)]\n" + definition(fields, "pub struct " + name + " {")
                        for name in ("Key", "Geometry"))
    probe = replace_once(probe, "// Preview records", records)
    pack = preview[preview.index("        pub(in crate::app::epub) fn visible_font"):preview.index("        /// The place of the caption")]
    probe = replace_once(probe, "// Preview storage", source(pack))
    for name in (*text, "leaves"):
        probe = replace_once(probe, f'"/{name}.rs"', f'"{work / name}.rs"')
    (work / "probe.rs").write_text(probe)
    exe = work / "probe"
    subprocess.run([*RUSTC, work / "probe.rs", "--extern", f"xp_ui={target / 'libxp_ui.rlib'}", "-o", exe],
                   check=True, capture_output=bool(fault), cwd=ROOT / "rust")
    return subprocess.run([exe], capture_output=True, text=True, timeout=30)


def main():
    with TemporaryDirectory() as directory:
        work = Path(directory)
        interface(work)
        result = build(work, work)
        if result.returncode:
            raise SystemExit(result.stdout + result.stderr)
        print(result.stdout, end="")
        if "--faults" in sys.argv[1:]:
            def reject(index):
                copy = work / str(index)
                copy.mkdir()
                return build(copy, work, FAULTS[index][1:]).returncode

            with ThreadPoolExecutor(4) as pool:
                for fault, code in zip(FAULTS, pool.map(reject, range(len(FAULTS)))):
                    assert code, f"accepted: {fault[0]}"
                    print(f"Rejected: {fault[0]}")


if __name__ == "__main__":
    main()
