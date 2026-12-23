"""Compare the Rust dialog record with the trace of the C++ presentation it replaced.

The record is startup/replay/dialog.rs without its device bindings. Its native services are
extracted from SimpleScreenPresentation.cpp and RustActivityAdapter.cpp and copy lists with the
shipping SleepListSource.cpp. native.golden was written by the retired DialogPresentation:
the traces of the named cases, and one digest over the traces of all cases.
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
from p03.check import H9, definition, fixture, replace_once

SIMPLE = ROOT / "src/components/SimpleScreenPresentation.cpp"
RECORD = ROOT / "rust/crates/xp-ffi/src/app/startup/replay/dialog.rs"


def between(source, start, end):
    at = source.index(start)
    return source[at:source.index(end, at)]


def world(work):
    """H9's allocator, renderer, list double and copied pixels, with this row's faults."""
    fake = fixture(work)
    fake = replace_once(fake, "static std::string scenario;",
                        "#define CHECK(ok) ((ok) ? (void)0 : (fprintf(stderr, \"%s:%d: %s\\n\", __FILE__, __LINE__, #ok), abort()))\n"
                        "static std::string scenario;")
    fake = replace_once(fake, "assert(p == current); current = nullptr;",
                        'if (p == current) current = nullptr; note("forget");')
    fake = replace_once(fake, "bool install() { return true; }", """
      const DetachedRows* below = nullptr;
      bool install() {
        note("install", history ? history->commands : -1);
        CHECK(!history || (history->source.owner == history && history->source.replay));
        return scenario != "install";
      }
      unsigned bands() const { return 7; }
      void publishRecord() {
        if (history && scenario != "interrupted") renderer.publishPresentation(&history->source);
      }
      bool screenHeader(const XpUiCommand&, XpUiRect, const char*, const char*, bool) { abort(); }""")
    # The band callback copies whole rows, so one byte is not enough.
    fake = replace_once(fake, "static uint8_t strip;", "static uint8_t strip[1024];")
    fake = replace_once(fake, "strip = 73;", "strip[0] = 73;")
    fake = fake.replace("return &strip;", "return strip;")
    # One header overload is enough here: dialogs have none.
    fake = replace_once(fake, definition(fake, "bool screenHeader(const XpUiCommand&, XpUiRect, const char* a"), "")
    fake = replace_once(fake, "(scene.command_count == 2 || scene.command_count == 4)", "scene.command_count > 0")
    # Shapes and clips reach the recorder without a resource.
    fake = replace_once(fake, "if (c.kind == XP_UI_CLEAR) continue;",
                        "if (c.kind != XP_UI_TEXT_HANDLE && c.kind != XP_UI_BITMAP && c.kind != XP_UI_PAGE) continue;")
    fake = replace_once(fake, "(history->source.owner || !p.resource_valid(p.context, 11, 1)) &&", "")
    fake = replace_once(fake, "for (auto& popup : history->popups) {",
                        'if (scenario == "record-fail") return false;\n    if (history) for (auto& popup : history->popups) {')
    return fake


def shipping():
    """The native services of the record, as the firmware compiles them."""
    simple = SIMPLE.read_text()
    adapter = (ROOT / "src/activities/RustActivityAdapter.cpp").read_text()
    return "\n".join([
        definition(simple, "struct SimpleBands {") + ";",
        definition(simple, "struct SimpleDelivery {") + ";", definition(simple, "struct SimpleBinding {") + ";",
        definition(adapter, "bool RustActivityAdapter::captureDialogUnderlay("),
        definition(simple, "struct DialogBinding {") + ";",
        definition(simple, "bool captureDialogParent("), definition(simple, "bool describeDialog("),
        definition(simple, "void* deliverDialog("), definition(simple, "bool recordDialog("),
        definition(simple, "class DeleteConfirmationOrigin final") + ";",
        definition(simple, "const void* retireDialog("),
        definition(simple, 'extern "C" const void* xp_native_dialog_begin('),
    ])


def recipe():
    """The record without xp_dialog_replay and its device services."""
    text = RECORD.read_text()
    return text[:text.index("pub(in crate::app) struct Device;")].replace("pub(in crate::app) ", "pub ")


def extract(work, services):
    simple = SIMPLE.read_text()
    (work / "fixture.inc").write_text(world(work))
    presenter = definition(simple, "void* xp_native_simple_band_prepare(XpSimpleScreen screen, const void* value")
    delivery = between(presenter, "  if ((screen == XP_SIMPLE_DIALOG || screen == XP_SIMPLE_PERCENT) && operands) {", "#endif")
    guard = between(presenter, "  if (!display.usesBandPath()", "#ifndef XP_HOME_BAND_TEST")
    owner = between(presenter, "  auto owner = makeUniqueNoThrow<SimpleBands>(renderer, *scene, *resources);\n  if (!owner) return nullptr;\n",
                    "  // Network descriptions measure")
    arm = between(presenter, "    case XP_SIMPLE_PERCENT:\n", "    default:")
    finish = "  if (!owner->prepare(screen) || !owner->frame.install()) return nullptr;\n"
    if presenter.count(finish) != 1:
        raise ValueError("The shared install moved")
    release = definition(simple, "void xp_native_simple_band_release(void* ptr)")
    tail = release[release.rindex("  owner->frame.publishRecord();"):release.rindex("}")]
    (work / "native.inc").write_text("\n".join([
        services,
        """static uint8_t paintedValid(void*, uint32_t handle, uint32_t generation) { return handle && generation == 1; }
static void paintedResource(void*, const XpGlyphTarget*, const XpUiCommand* c, XpUiRect) { note("paint", c->resource); }
static void* prepare(XpSimpleScreen screen, const XpUiScene* scene, void* operands) {
  const XpUiPaint paint{nullptr, nullptr, nullptr, paintedValid, paintedResource};
  const auto* resources = &paint;""",
        delivery + guard + owner + "  switch (screen) {\n" + arm + "    default:\n      abort();\n  }\n" +
        finish + "  return owner.release();\n}",
        "static void releaseFrame(SimpleBands* owner) {\n" + tail.replace("#endif\n", "") + "}\n"]))
    view = (ROOT / "rust/crates/xp-ui/src/utility/view.rs").read_text()
    (work / "layout.rs").write_text(definition(view, "pub struct Layout {").replace("pub struct", "#[repr(C)]\npub struct"))


def rustc(*args, lints="-Dwarnings"):
    subprocess.run(["rustc", "--edition=2021", lints, *args], check=True, cwd=ROOT / "rust")


def run(work, record=None, services=None):
    extract(work, services or shipping())
    # Native.cpp includes its neighbours first, so it must stand next to the generated files.
    for name in ("probe.rs", "device.rs", "Native.cpp"):
        (work / name).write_text((HERE / name).read_text().replace("../../../rust", str(ROOT / "rust")))
    (work / "recipe.rs").write_text(record or recipe())
    rustc("--target", "riscv32imc-unknown-none-elf", "--crate-type=lib", "--emit=metadata",
          work / "device.rs", "-o", work / "libdevice.rmeta")
    library = work / "libprobe.a"
    rustc("--crate-type=staticlib", "-Cpanic=abort", "-Cdebug-assertions=on", work / "probe.rs", "-o", library)
    exe = work / "dialog"
    subprocess.run([os.environ.get("CXX", "c++"), "-std=c++20", "-UNDEBUG", "-DFREEINK_DEVICE_X3=1",
                    "-I", ROOT / "lib/GfxRenderer", "-I", ROOT / "rust/crates/xp-ffi/include",
                    "-I", ROOT / "freeink-sdk/libs/ui/FreeInkUI/include", "-I", work, "-I", H9,
                    work / "Native.cpp", library, "-ldl", "-pthread", "-o", exe], check=True)
    result = subprocess.run([exe], capture_output=True, encoding="utf-8", timeout=120)
    if result.returncode:
        raise SystemExit(f"exit {result.returncode}\n{result.stderr}")
    expected = (HERE / "native.golden").read_text().splitlines(True)
    actual = result.stdout.splitlines(True)
    if expected != actual:
        raise SystemExit("".join(unified_diff(expected, actual, "native.golden", "Rust")))
    return result.stdout


if __name__ == "__main__":
    with TemporaryDirectory() as directory:
        print(run(Path(directory).resolve()).splitlines()[-1])
