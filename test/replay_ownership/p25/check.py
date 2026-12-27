"""Run the pictures that crash, message, dialogs and keyboard keep in their own storage.

The records, the shared record module, the kept question and the whole Rust list frame are the
shipping texts. world.rs of this folder adds the activities to the doubles of p33: a plan
is one byte made from the commands, and every leaf is one event. With --faults, also check
that seeded defects in the shipping texts fail.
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
from test_popup_resource import replace_once  # noqa: E402

APP = ROOT / "rust/crates/xp-ffi/src/app"
UI = ROOT / "rust/crates/xp-ui/src"
FRAME = HERE.parent / "p33/frame.rs"
# Shipping modules by their place in the crate `app`.
MODULES = ("scene/shown_list", "scene/kept", "scene/kept_list", "scene/list/layered", "scene/list/layers",
           "scene/list/leaves", "scene/list/memo", "scene/list/sleep_copy", "presentation_source",
           "startup/replay", "startup/replay/dialog", "startup/replay/dialog/kept", "keyboard/replay")
# Host pointers need larger blocks. The firmware build checks the real sizes.
SIZES = {
    "scene/list/layered": (("const FRAME_BYTES: usize = 248;", "const FRAME_BYTES: usize = 1024;"),
                           ("const FROZEN_BYTES: usize = 76;", "const FROZEN_BYTES: usize = 1024;")),
    "startup/replay": (("    assert!(size_of::<Message>() == size_of::<[Command; 2]>());\n    assert!(align_of::<Message>() == align_of::<Command>());\n", ""),),
}
WORLD = (
    ("pub fn text_width(&self, _: abi::Text, _: i32, _: u8) -> i32 {\n            unreachable!()",
     "pub fn text_width(&self, text: abi::Text, _: i32, _: u8) -> i32 {\n            8 * text.len as i32"),
    ("mod xp_core {\n", "mod xp_core {\n    pub mod i18n {\n        pub mod ids {\n" + "".join(
        f"            pub const {name}: u16 = {i + 1};\n" for i, name in enumerate(
            ("STR_CRASH_TITLE", "STR_BACK", "STR_SELECT", "STR_DIR_UP", "STR_DIR_DOWN", "STR_DELETE_ITEM_CONFIRM",
             "STR_CANCEL", "STR_CONFIRM"))) + "        }\n    }\n"),
    ("pub mod scene;\n", "pub mod scene;\n    pub mod utility {\n        pub const TITLE: u32 = 1;\n"
     "        pub const FOOTER: u32 = 9;\n    }\n    include!(\"keys.rs\");\n"),
    ("    pub struct App {\n", "    include!(\"world.rs\");\n    pub struct App {\n        pub navigation: Navigation,\n"),
    ("    pub mod abi {\n", "    pub mod abi {\n        pub use super::Resources;\n"),
    ("    pub mod hints {\n", "    pub mod hints {\n        pub unsafe fn paint(r: &crate::app::Resources, labels: &[crate::app::abi::Text],\n"
     "                clip: Option<crate::xp_ui::scene::Rect>) {\n            assert!(clip.is_some());\n"
     "            paint_ordered(r, labels, None, false)\n        }\n"),
    ("        pub mod children {\n", "        pub use super::percent::{percent_leaf, percent_page};\n        pub mod children {\n"),
    ("    pub mod scene {\n", "    pub mod scene {\n        pub mod kept;\n        pub mod kept_list;\n        pub mod shown_list;\n        pub struct Painted<'a>(&'a ());\n"),
    ("            pub mod layers;\n", "            pub use crate::app::presentation_source::{Operations, Replay, Rows, Use};\n"
     "            pub mod memo;\n            pub mod layers;\n"),
    ("            unsafe fn xp_native_source_publish(source: *const c_void) {\n",
     "            pub unsafe fn xp_native_source_publish(source: *const c_void) {\n                crate::app::publish(source);\n"),
    ("event(format_args!(\"publish{}\", source as usize));", "event(\"publish\");"),
    ("            unsafe fn xp_native_splash_adopt(", "            pub unsafe fn xp_native_splash_adopt("),
    ("                assert_eq!(out as usize, 0x55);\n                world(|w| w.adopted = (frame, operations));\n",
     "                crate::app::adopt(out, frame, operations);\n"),
    ("            unsafe fn target() -> Target {", "            pub unsafe fn target() -> Target {"),
    ("            mod record {\n", "            pub mod record {\n                pub unsafe fn space(font: i32) {\n"
     "                    event(format_args!(\"space{font}\"));\n                }\n"),
    ("let mut plan = plan(world(|w| w.list))?;", "let mut plan = plan(crate::app::ink(scene.commands))?;"),
    ("                        for c in scene.commands.iter().filter(|c| c.resource != 0) {\n"
     "                            assert!(valid(recorder.context, c.resource, 1));\n"
     "                            assert!(!valid(recorder.context, c.resource, 2));\n",
     "                        for c in scene.commands.iter().filter(|c| c.resource != 0 || c.kind == 3) {\n"
     "                            if c.resource != 0 && !valid(recorder.context, c.resource, c.generation) {\n"
     "                                return Err(Refusal::Request);\n                            }\n"
     "                            let text = &scene.text[usize::from(c.text_start)..][..usize::from(c.text_len)];\n"),
    ("if !paint(recorder.context, &mut *plan, c, clip, std::ptr::null(), 0) {",
     "if !paint(recorder.context, &mut *plan, c, clip, text.as_ptr(), text.len()) {"),
)
FAULTS = (
    ("a record that is not empty before the end", "scene/shown_list", "        receipt: Receipt::default(),\n        status: None,\n    });\n    let style",
     "        receipt: slot.read().receipt,\n        status: None,\n    });\n    let style"),
    ("a message that is published after a part", "startup/replay", "publish: Publish::Complete,", "publish: Publish::Always,"),
    ("a crash that is not published after a part", "startup/replay", "publish: Publish::Always,", "publish: Publish::Complete,"),
    ("a published record without its receipt", "scene/shown_list", "        (*slot).receipt = shown.receipt;\n", ""),
    ("a parent that ends before the panel", "scene/shown_list", "        _below: below,\n",
     "        _below: { drop(below); None },\n"),
    ("a dialog without its parent", "scene/shown_list", "        below: below\n            .as_mut()\n            .and_then(|rows| Below::new(ptr::from_mut(&mut **rows).cast())),\n",
     "        below: None,\n"),
    ("a copy of another screen", "scene/shown_list", "    if !xp_native_simple_current(slot.cast()) {\n        return false;\n    }\n", ""),
    ("a header that samples its status again", "scene/shown_list", "        sample: (*slot).status,\n", "        sample: None,\n"),
    ("a crash report of another screen", "startup/replay", "out.is_null() || !xp_native_simple_current(slot)", "out.is_null()"),
    ("a message that lends its live text to sleep", "startup/replay", "if repeat && !out.is_null() {", "if false {"),
    ("a message at another line", "startup/replay", "                y: label.y,\n", "                y: 0,\n"),
    ("a parent below a full dialog", "startup/replay/dialog", "        facts.parent = ptr::null_mut();\n", ""),
    ("a parent that sleep cannot repeat", "startup/replay/dialog", "capture_parent(&facts, rows, true)", "capture_parent(&facts, rows, false)"),
    ("a kept question without the painted row", "startup/replay/dialog", "S::keep(layout, body, selection);", "S::keep(layout, body, 0);"),
    ("an interval that is kept", "startup/replay/dialog", "retiring.filter(|_| parent.is_null())", "retiring"),
    ("a dialog that is not forgotten", "startup/replay/dialog", "    S::retire(layout);\n    parent", "    parent"),
    ("the title is borrowed", "startup/replay/dialog/kept", "        ptr::copy_nonoverlapping(bytes.as_ptr(), copy.as_ptr(), bytes.len());\n        Some(Self(copy))",
     "        dealloc(copy.as_ptr(), Layout::for_value(bytes));\n        Some(Self(NonNull::new_unchecked(text.cast_mut())))"),
    ("the title leaks", "startup/replay/dialog/kept", "            dealloc(self.0.as_ptr(), layout);\n", "            let _ = layout;\n"),
    ("another button is selected", "startup/replay/dialog/kept", "shown.selection,", "1 - shown.selection,"),
    ("a refused title is an empty question", "startup/replay/dialog/kept", "    if let Some(title) = Title::copy(body) {",
     "    let title = Title::copy(body).or_else(|| Title::copy(c\"\".as_ptr().cast()));\n    if let Some(title) = title {"),
    ("the picture of another keyboard", "keyboard/replay", "keyboard.host().object.as_ptr() != raw", "false"),
    ("a keyboard with a new header", "keyboard/replay", "                status: image.status,\n", "                status: None,\n"),
    ("keys without the font of their tips", "keyboard/replay", "            let _files = record::space(paint::small_font());\n", ""),
)


def write(work, fault=None):
    texts = {name: (APP / f"{name}.rs").read_text() for name in MODULES}
    for name, changes in SIZES.items():
        for change in changes:
            texts[name] = replace_once(texts[name], *change)
    if fault:
        texts[fault[0]] = replace_once(texts[fault[0]], *fault[1:])
    # Bind the icon sink in the same way as the P33 frame.
    leaves = texts["scene/list/leaves"]
    draw = "header(plan, command, clip, h, sample, Source::List)"
    leaves = replace_once(leaves, draw, "{ assert!(h.cut.is_null()); " + draw + " }")
    # Replay drives a synthetic font provider and a transcript sink.
    start = leaves.index("// The render lock pins the native facts")
    end = leaves.index("/// Record one leaf", start)
    fake = (HERE.parents[1] / "text_golden/draw_inputs/header_j5j.rs.txt").read_text()
    leaves = leaves[:start] + 'extern "C" {\n' + fake + '}\n' + leaves[end:]
    actions = re.search(r"    pub\(in crate::app\) fn xp_native_header_actions\([^)]+\);", leaves)[0]
    texts["scene/list/leaves"] = replace_once(leaves, actions, "") + "\nuse crate::native::xp_native_header_actions;\n"
    texts["startup/replay/menu"] = ""
    # The doubles are more visible than the shipping types.
    texts["presentation_source"] = texts["presentation_source"].replace("pub(in crate::app)", "pub")
    texts["scene/list/tests"] = (HERE / "tests.rs").read_text()
    for name, text in texts.items():
        at = work / "app" / f"{name}.rs"
        at.parent.mkdir(parents=True, exist_ok=True)
        at.write_text(re.sub(r"(?<![:\w])(xp_ui|xp_core)::", r"crate::\1::", text))
    (work / "xp_ui").mkdir()
    for name in ("scene.rs", "header.rs", "header", "theme.rs", "network/wifi_resources"):
        dst = work / "xp_ui" / name
        dst.parent.mkdir(exist_ok=True)
        dst.symlink_to(UI / name)
    (work / "app/scene/list/progress.rs").write_text(
        re.sub(r"(?<![:\w])(xp_ui|xp_core)::", r"crate::\1::", (APP / "scene/list/progress.rs").read_text()))
    (work / "display_source.rs").write_text((ROOT / "rust/crates/xp-ffi/src/display/source.rs").read_text())
    main = FRAME.read_text()
    # P33 paints a themed list. These two callers supply the rectangle themselves.
    start = main.index("        assert!(theme_rect);")
    stop = main.index("        facts.rect =", start)
    main = main[:start] + '''        assert!(!theme_rect && trailing.is_null());
        event(format_args!("header {} {}", CStr::from_ptr(title).to_str().unwrap(),
                           CStr::from_ptr(percent).to_str().unwrap()));
''' + main[stop:]
    main = replace_once(main, "        facts.trailing_width = 30;\n", "")
    main = replace_once(main, "        assert!(back.w > 0 && search.w == 0);",
                        '        assert_eq!(search.w, 0);\n        event(format_args!("back{}", u8::from(back.w > 0)));')
    listing = main.index("            type Raw = *mut c_void;\n            pub type Use")
    main = main[:listing] + "            type Raw = *mut c_void;\n" + main[main.index("            unsafe fn freeink_x3_abandon_band"):]
    for change in WORLD:
        main = replace_once(main, *change)
    for name in ("world.rs", "keys.rs"):
        main = main.replace(f'include!("{name}");', (HERE / name).read_text())
    (work / "main.rs").write_text(main)


QR_FAULTS = (
    ("a QR bitmap that ends before the plan", "    let image = Image {\n        bits: bits.as_ptr(),",
     "    let raw = bits.as_ptr();\n    drop(bits);\n    let image = Image {\n        bits: raw,"),
    ("an encoder that fails",
     "    if !super::qr::fill(services, payload, version, Some(&mut bits), bytes) {\n        return false;\n    }\n",
     "    super::qr::fill(services, payload, version, Some(&mut bits), bytes);\n"),
)


def codes(work, *changes):
    """The recorder of the QR code has its own small world, qr.rs."""
    text = (APP / "qr_plan.rs").read_text()
    for old, new in zip(changes[::2], changes[1::2]):
        text = replace_once(text, old, new)
    text = text.replace("pub(super)", "pub")
    (work / "app").mkdir(parents=True)
    (work / "app/qr_plan.rs").write_text(re.sub(r"(?<![:\w])(xp_ui|xp_core)::", r"crate::\1::", text))
    (work / "main.rs").write_text((HERE / "qr.rs").read_text())
    subprocess.run(["rustc", "--edition=2021", "-Cdebug-assertions=on", "-Awarnings", work / "main.rs", "-o",
                    work / "codes"], check=True)
    return subprocess.run([work / "codes"], capture_output=True, encoding="utf-8", timeout=30)


def run(work, fault=None):
    write(work, fault)
    exe = work / "records"
    subprocess.run(["rustc", "--edition=2021", "-Cdebug-assertions=on", "-Awarnings", '--cfg=feature="display-uc8253"',
                    work / "main.rs", "-o", exe], check=True, capture_output=bool(fault))
    return subprocess.run([exe], capture_output=True, encoding="utf-8", timeout=30)


if __name__ == "__main__":
    with TemporaryDirectory() as directory:
        work = Path(directory)
        (work / "shipping").mkdir()
        result = run(work / "shipping")
        if result.returncode:
            raise SystemExit(result.stdout + result.stderr)
        print(result.stdout, end="")
        result = codes(work / "qr")
        if result.returncode:
            raise SystemExit(result.stdout + result.stderr)
        print(result.stdout, end="")
        if "--faults" in sys.argv[1:]:
            def reject(index):
                copy = work / str(index)
                copy.mkdir()
                return run(copy, FAULTS[index][1:]).returncode

            with ThreadPoolExecutor(3) as pool:
                accepted = 0
                for fault, code in zip(FAULTS, pool.map(reject, range(len(FAULTS)))):
                    print("Rejected:" if code else "ACCEPTED:", fault[0])
                    accepted += not code
                for index, (name, *changes) in enumerate(QR_FAULTS):
                    code = codes(work / f"qr{index}", *changes).returncode
                    print("Rejected:" if code else "ACCEPTED:", name)
                    accepted += not code
            raise SystemExit(bool(accepted))
