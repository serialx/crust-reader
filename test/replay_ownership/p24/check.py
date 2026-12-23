"""Compare the panel passes and composed frames of the image viewer with their Rust owners.

The scripted world, the viewer session and the switch of row 23 come from p23. This row adds
the shipping list frame and popup entry, and a panel that reads planes and makes mistakes.
The native side is ViewerBands.cpp and ResidentImageFrame.cpp as shipped. The Rust side has
the edits of p23.SWITCH and of SWITCH below, which row 24 makes at its activation.
native.golden keeps the native trace for the time after that.
"""
from difflib import unified_diff
import os
from pathlib import Path
import subprocess
import sys
from tempfile import TemporaryDirectory

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[2]
sys.path.insert(0, str(HERE.parent))
from p23 import check as p23
from p23.check import definition, replace_once

P23 = p23.HERE
BANDS = "bands_switched.rs"
# composed.rs calls these.
VISIBLE = tuple((f"\n{item}", f"\npub(super) {item}") for item in (
    "struct Popup {", "enum Prepare {", "unsafe fn prepare(op: Prepare, args: Raw) -> bool {", "fn raw<T>(item"))
SWITCH = VISIBLE + (
    ("use core::mem;\n", "use composed::Composed;\nuse core::mem;\n"),
    # The operations of the native frame that stay until rows 39 to 41.
    ("    Install,\n    Bw,\n    Lsb,\n    Msb,\n    Detach,\n    Bare,\n    Underlay,\n    Diagnostic,\n",
     "    Compose,\n    Lend,\n"),
    ("fn confirmation(path: &[u8], selection: u8) -> Raw {\n    unsafe {\n        xp_native_dialog_begin(",
     "fn confirmation(path: &[u8], selection: u8) -> Option<Composed> {\n    unsafe {\n"
     "        let frame = xp_native_dialog_begin("),
    ("            selection,\n        )\n        .cast_mut()\n    }",
     "            selection,\n        );\n        Composed::adopt(frame.cast_mut())\n    }"),
    ("""    let mut d = Diagnostic { loan, scene, paint };
    if !prepare(Prepare::Diagnostic, raw(&mut d)) {
        return false;
    }
    if !loan.replaying() {
        refresh(Refresh::Half);
        prepare(Prepare::Drop, d.loan.context);
    }
    true
""", """    let Some(frame) = Composed::scene(scene, paint) else {
        return false;
    };
    if loan.replaying() {
        return frame.lend(None, loan);
    }
    if !frame.show() {
        return false;
    }
    refresh(Refresh::Half);
    true
"""),
    ("""        let mut slot = MaybeUninit::<[usize; 40]>::uninit();
        let frame = slot.as_mut_ptr().cast();
        if !prepare(
            Prepare::Install,
            raw(&mut Install {
                frame,
                page: page.map_or(ptr::null_mut(), |p| p.pixels),
            }),
        ) {
            return false;
        }
""", """        let mut slot = MaybeUninit::uninit();
        let image = page.map_or(ptr::null_mut(), |p| p.pixels);
        let Some(mut panel) = passes::install(&mut slot, image) else {
            return false;
        };
"""),
    ("prepare(Prepare::Lsb, frame);", "panel.select(1);"),
    ("prepare(Prepare::Msb, frame);", "panel.select(2);"),
    ("prepare(Prepare::Bw, frame);", "panel.select(0);"),
    ("        prepare(Prepare::Detach, frame)\n", "        true\n"),
    ("""        let mut req = Replay {
            loan,
            page: ptr::null_mut(),
            confirmation: ptr::null_mut(),
            popups: self.popups.as_mut_ptr(),
        };
        match self.base {
            Base::Confirmation => {
                req.confirmation = confirmation(self.path, self.flags);
                if req.confirmation.is_null() {
                    return false;
                }
            }
""", """        let frame = match self.base {
            Base::Confirmation => confirmation(self.path, self.flags),
"""),
    ("                Err(Error::Io) => {}\n",
     "                Err(Error::Io) => unsafe { Composed::over(ptr::null_mut()) },\n"),
    ("                    req.page = page.take();\n", "                    unsafe { Composed::over(page.take()) }\n"),
    ("""            _ => {}
        }
        unsafe { prepare(Prepare::Underlay, raw(&mut req)) }
""", """            _ => unsafe { Composed::over(ptr::null_mut()) },
        };
        frame.is_some_and(|f| unsafe { f.lend(Some(&mut self.popups), loan) })
"""),
    ("""                let frame = confirmation(path, selection);
                if frame.is_null() {
                    false
                } else {
                    unsafe {
                        let ok = prepare(Prepare::Show, frame);
                        if ok {
                            refresh(Refresh::Fast)
                        }
                        prepare(Prepare::Drop, frame);
                        ok
                    }
                }
""", """                confirmation(path, selection).is_some_and(|frame| {
                    let ok = unsafe { frame.show() };
                    if ok {
                        refresh(Refresh::Fast)
                    }
                    ok
                })
"""),
    # The gate counts exported functions only.
    ("            progress: Default::default(),\n        }\n    }\n",
     "            progress: Default::default(),\n        }\n    }\n"
     "    #[export_name = \"xp_viewer_underlay_replay\"]\n"),
)
RETIRED = ("struct Replay", "struct Install", "struct Diagnostic")
METHODS = ("releaseDetachedRows", "deliver", "prepare", "collect", "recordList", "freezeResources", "paintRows",
           "prepareRaster", "prepareWhite", "stamp", "reservePopupPlans", "recordPopups", "restorePopups",
           "submitPopup", "operationSignature", "checkPixels", "install")


def switch(bands):
    """Row 24's edits of a bands.rs that has the edits of row 23."""
    for name in RETIRED:
        bands = replace_once(bands, "#[repr(C)]\n" + definition(bands, f"{name} {{") + "\n", "")
    for before, after in SWITCH:
        bands = replace_once(bands, before, after)
    return bands


def switch_native(source, adapter):
    """ViewerBands.cpp after rows 23 and 24."""
    for signature in ("struct Install {", "struct Replay {", "struct Diagnostic {", "struct Frozen {"):
        source = replace_once(source, definition(source, signature) + ";\n", "")
    for signature in ("bool bare(", "bool underlay("):
        source = replace_once(source, definition(source, signature) + "\n", "")
    source = replace_once(source, definition(source, "bool diagnostic(Diagnostic& d)") + "\n", adapter)
    source = replace_once(source, "{ Capture, Install, Bw, Lsb, Msb, Detach, Bare, Underlay, Diagnostic, Show, Drop }",
                          "{ Capture, Compose, Lend, Show, Drop }")
    start = source.index("    case Prepare::Install: {")
    end = source.index("    case Prepare::Show:")
    return source[:start] + """    case Prepare::Compose: {
      auto& request = *static_cast<Compose*>(ptr);
      return request.scene ? composeScene(request) : compose(request);
    }
    case Prepare::Lend:
      return lend(*static_cast<Lend*>(ptr));
""" + source[end:]


def frame(edit):
    listing = edit(ROOT / "src/components/ListBandPresentation.cpp")
    header = edit(ROOT / "src/components/ListBandPresentation.h")
    charge = listing.index("constexpr size_t planArrayOverhead")
    parts = [definition(header, "class UiPlanMetrics {") + ";",
             replace_once(definition(header, "class ListBandPresentation {"), " private:", " public:") + ";",
             listing[charge:listing.index(";", charge) + 1]]
    parts += [definition(listing, name) for name in (
        "uint32_t digest(", "ListBandPresentation::ListBandPresentation(",
        "ListBandPresentation::~ListBandPresentation(",
        "size_t ListBandPresentation::planBytes(", "uint32_t ListBandPresentation::feed(")]
    parts.insert(5, definition(listing, "struct ListBandPresentation::Frozen {") + ";")
    parts += [definition(listing, f"bool ListBandPresentation::{name}(") for name in METHODS]
    return replace_once("\n".join(parts), "makeUniqueNoThrow<OwnedPlan[]>(length)", "planSlots<OwnedPlan[]>(length)") + "\n"


def extract(work, edits):
    def edit(path):
        text = path.read_text()
        for name, before, after in edits:
            if name == path.name:
                text = replace_once(text, before, after)
        return text

    p23.extract(work, edits)
    app = work / "app"
    (app / BANDS).write_text(switch((app / BANDS).read_text()))
    (app / BANDS).write_text(edit(app / BANDS))
    (app / "passes.rs").write_text(edit(HERE / "passes.rs"))
    # Here xp_ui is a module, not a crate.
    (app / "composed.rs").write_text(edit(HERE / "composed.rs") + "use super::xp_ui;\n")
    for name in ("shipping.rs", "switched.rs"):
        path = app / name
        text = replace_once(path.read_text(), "bands::diagnostic(loan, &Default::default(), &Default::default())",
                            "bands::diagnostic(loan, &*p24_scene(id, flags), &*p24_paint())")
        text = replace_once(text, "    fn p23_diagnostic() -> bool;\n",
                            "    fn p23_diagnostic() -> bool;\n"
                            "    fn p24_scene(id: u16, flags: u8) -> *const xp_ui::ffi::SceneView;\n"
                            "    fn p24_paint() -> *const xp_ui::ffi::Paint;\n")
        if name == "switched.rs":
            text = replace_once(text, "mod rows;\n", "use crate::panel;\nmod rows;\nmod passes;\nmod composed;\n")
        path.write_text(text)
    source = ROOT / "rust/crates/xp-ffi/src/display/source.rs"
    (work / "probe.rs").write_text(f'{(P23 / "probe.rs").read_text()}\n#[path = "{source}"]\nmod display_source;\n'
                                   + (HERE / "services.rs").read_text())
    (work / "c3.rs").write_text((HERE / "c3.rs").read_text().replace("SOURCE", str(source)))
    (work / "frame.inc").write_text(frame(edit))
    (work / "switched.inc").write_text(replace_once(
        switch_native((work / "ViewerBands.cpp").read_text(), edit(HERE / "Adapter.h")),
        "\nnamespace viewer {", "\nnamespace viewer_switched {").replace("}  // namespace viewer\n", "}\n"))
    theme = edit(ROOT / "src/components/themes/BaseTheme.cpp")
    (work / "popup.inc").write_text(
        "static void refreshPopup(const GfxRenderer& renderer) { renderer.displayBuffer(HalDisplay::FAST_REFRESH); }\n"
        + "static " + definition(theme, "bool drawSourcePopup(") + "\n"
        + definition(theme, 'extern "C" bool xp_native_popup_band(') + "\n")


def run(work, edits=()):
    extract(work, edits)
    p23.rustc("-Dwarnings", "--target", "riscv32imc-unknown-none-elf", "--crate-type=lib", "--emit=metadata",
              work / "c3.rs", "-o", work / "libc3.rmeta")
    library = work / "libprobe.a"
    p23.rustc("--crate-type=staticlib", "-Cpanic=abort", "-Cdebug-assertions=on", work / "probe.rs", "-o", library)
    exe = work / "passes"
    subprocess.run([os.environ.get("CXX", "c++"), *p23.FLAGS, "-O3", "-DVIEWER_PASSES",
                    "-I", work, "-I", HERE, "-I", P23, "-I", ROOT / "src/components", "-I", ROOT / "lib/Memory",
                    "-I", ROOT / "lib/GfxRenderer",
                    "-I", ROOT / "rust/crates/xp-ffi/include", P23 / "Native.cpp", library, "-ldl", "-pthread",
                    "-o", exe], check=True)
    result = subprocess.run([exe], capture_output=True, encoding="utf-8", timeout=180)
    if result.returncode:
        raise SystemExit(result.stderr or f"exit {result.returncode}")
    return result.stdout


if __name__ == "__main__":
    with TemporaryDirectory() as directory:
        output = run(Path(directory).resolve())
    expected = (HERE / "native.golden").read_text()
    if output != expected:
        raise SystemExit("".join(unified_diff(expected.splitlines(True), output.splitlines(True), "native.golden",
                                              "native and Rust")))
    print(output.splitlines()[-1])
