"""Observe the shipping owners together. Only the temporary compiler inputs have trace calls."""
from difflib import unified_diff
import os
from pathlib import Path
import subprocess
import sys
from tempfile import TemporaryDirectory

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[2]
sys.path.insert(0, str(HERE.parent))
from kept import check as kept
from kept.check import definition, replace_once
from p33 import check as layers
from p34 import check as shown

APP = ROOT / "rust/crates/xp-ffi/src/app"


def observe(path):
    """Report the counter and its old value while the owner is live, before either language writes it."""
    body = path.read_text()
    if path == kept.SOURCE:
        for operation, delta in (("add", 1), ("sub", -1)):
            at = ("if (" if delta < 0 else "") + f"references.fetch_{operation}("
            body = replace_once(body, at, f"picture_ref(&references, {delta}, references.load()); " + at)
    if path == kept.KEPT:
        at = "    Some(screen)\n"
        body = replace_once(body, at, "    picture_new(owner.cast(), ptr::addr_of!((*owner).references));\n" + at)
        at = "        (*references).fetch_add("
        body = replace_once(body, at, "        picture_ref(references, count as i32, "
                            "(*references).load(core::sync::atomic::Ordering::Relaxed));\n" + at)
        at = "    drop(Box::from_raw(head.cast::<Stored<T>>()))"
        body = replace_once(body, at, "    picture_drop(head.cast());\n" + at)
        body += """
extern "C" {
    fn picture_new(owner: Raw, counter: *const AtomicU32);
    fn picture_ref(counter: *const AtomicU32, delta: i32, old: u32);
    fn picture_drop(owner: Raw);
}
"""
    return body


def lists(work):
    """Connect p33's real list frame to the renderer instead of its event sink."""
    layers.stage_frame(work)
    scene = work / "app/scene"
    (scene / "kept.rs").write_text(observe(kept.KEPT))
    for name in ("kept_list.rs", "list/memo.rs"):
        (scene / name).write_bytes((APP / "scene" / name).read_bytes())
    (scene / "list/picture.rs").write_bytes((HERE / "probe.rs").read_bytes())
    tests = scene / "list/tests.rs"
    tests.write_text(tests.read_text() + '\n#[path = "picture.rs"] mod picture;\n')
    shown_list = (APP / "scene/shown_list.rs").read_text()
    (scene / "shown_list.rs").write_text(
        "use crate::xp_ui::scene::Command;\n" +
        definition(shown_list, "pub(in crate::app) unsafe trait Record") + "\n" +
        definition(shown_list, "unsafe impl<const N: usize> Record for [Command; N]") + "\n" +
        definition(shown_list, "pub(in crate::app) fn withdraw<"))
    path = work / "main.rs"
    source = path.read_text()
    source = replace_once(source, "mod app {", "extern crate layer as _; extern crate redraw as _; mod app {")
    source = replace_once(source, "pub mod scene {\n        pub fn shape", """pub mod scene {
        pub mod kept;
        pub mod kept_list;
        pub mod shown_list;
        pub fn shape""")
    source = replace_once(source, "            pub mod layers;", """
            pub mod memo;
            pub type Replay = unsafe extern "C" fn(Raw, Use, Raw, Raw, bool) -> bool;
            extern "C" {
                fn xp_native_source_publish(source: *const c_void);
                pub(super) fn xp_native_splash_adopt(out: Raw, frame: Raw, operations: *const Operations);
            }
            pub mod layers;""")
    for kind in ("Operations", "Rows"):
        source = replace_once(source, f"pub struct {kind} {{", f"#[repr(C)] pub struct {kind} {{")
    for name in ("xp_native_source_publish", "xp_native_splash_adopt"):
        source = replace_once(source, definition(source, f"unsafe fn {name}("), "")
    # The allocator sees both Rust crates. p33 keeps its event storage outside the count.
    source = replace_once(source, "if left == 1 {", 'extern "C" { fn permit() -> bool; } if !permit() {')
    source = replace_once(source, "unsafe fn target() -> Target", "pub(super) unsafe fn target() -> Target")
    # The p33 panel only reads bands. Here a refresh also clears the old publication
    # as GfxRenderer::displayBuffer does, even when the list slot is reused.
    source = replace_once(source, "fn refresh(kind: &str) {", """fn refresh(kind: &str) {
        extern "C" { fn p34_refresh(kind: u8); }
        unsafe { p34_refresh(1) }""")
    path.write_text(source)
    return path


def build(work):
    kept.shipping(work, observe)
    native = ROOT / "src/activities"
    entries = [(kept.READER, "void xp_native_source_forget"),
               (native / "RustActivityAdapter.cpp", "const PresentationSource* xp_native_recorded_source"),
               (ROOT / "src/components/MenuPresentation.cpp", "void xp_native_menu_forget")]
    entries.append((native / "boot_sleep/StartupResources.cpp", "void xp_native_splash_adopt"))
    sleep = native / "boot_sleep/SleepRows.cpp"
    entries.extend((sleep, name) for name in
                   ("bool xp_native_sleep_capture", "void xp_native_sleep_unpublish", "void xp_native_replay_publish",
                    "const PresentationSource* xp_native_sleep_displayed"))
    (work / "native.inc").write_text("\n".join(
        definition(path.read_text(), f'extern "C" {name}(') for path, name in entries))

    # p34 supplies the physical interface for the real flash, redraw and Quick Resume.
    shown.rust_probe(work)
    # Formatting a host-only log uses an infallible allocation outside the firmware.
    probe = work / "probe.rs"
    probe.write_text(replace_once(probe.read_text(), 'let text = format!("{text}");',
                                  'let _ = text; let text = "";'))
    for path in ("shown.rs", "shown/saved.rs"):
        (work / Path(path).name).write_bytes((APP / "scene" / path).read_bytes())
    flags = ["rustc", "--edition=2021", "-Cpanic=abort", "-Cdebug-assertions=on", "-Aunused-imports"]
    env = dict(os.environ, RUSTC_BOOTSTRAP="1")
    redraw = work / "libredraw.rlib"
    subprocess.run([*flags, "--crate-type=rlib", "--crate-name=redraw", work / "probe.rs", "-o", redraw],
                   cwd=ROOT / "rust", env=env, check=True)
    main = lists(work)
    archive = work / "picture.a"
    subprocess.run([*flags, "--crate-type=staticlib", '--cfg=feature="display-uc8253"',
                    "--extern", f"redraw={redraw}", *kept.library(work, observe), main, "-o", archive],
                   cwd=ROOT / "rust", env=env, check=True)
    return kept.run(work, HERE / "Picture.cpp", archive)


def main():
    with TemporaryDirectory() as directory:
        result = build(Path(directory).resolve())
    if result.returncode:
        raise SystemExit(result.stdout + result.stderr)
    parts = result.stdout.split("=== ")
    if parts[0] or len(parts) != 4:
        raise SystemExit("Missing or unexpected picture trace")
    for name, trace in zip(("navigation", "sleep", "refusals"), parts[1:]):
        label, actual = trace.split("\n", 1)
        if label != name:
            raise SystemExit(f"Expected {name}, got {label}")
        path = HERE / f"{name}.txt"
        expected = path.read_text()
        if actual != expected:
            raise SystemExit("".join(unified_diff(expected.splitlines(True), actual.splitlines(True),
                                                 path.name, "observed")))
        print(f"{name}: {len(actual.splitlines())} lines matched")


if __name__ == "__main__":
    main()
