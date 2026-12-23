"""Exercise the stored Rust callbacks and the production sleep copier."""
import os
from pathlib import Path
import subprocess
import sys
from tempfile import TemporaryDirectory

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[2]
H9 = HERE.parent / "h9"
sys.path.insert(0, str(ROOT / "test/reader_lifecycle"))
from test_popup_resource import definition, replace_once


def fixture(work):
    source = ROOT / "src/components"
    listing = (source / "ListBandPresentation.h").read_text()
    header = (source / "SleepListSource.h").read_text()
    body = (source / "SleepListSource.cpp").read_text()
    (work / "sleep.inc").write_text(
        header[header.index("struct SleepListLeaf {"):header.rindex("#endif")] +
        body[body.index("namespace {"):body.rindex("#endif")])
    (work / "receipt.inc").write_text("\n".join(
        definition(listing, name) + ";" for name in ("struct Popup {", "struct Receipt {")))
    # Use H9's allocator, renderer and detached pixels with simple lists.
    fixture = (H9 / "Reference.cpp").read_text().split("struct Activity {")[0]
    fixture = replace_once(fixture, "int raw() { return 0; }", "void* raw() { return nullptr; }")
    fixture = replace_once(fixture, "explicit UiPlanMetrics(int) {}", "explicit UiPlanMetrics(void*) {} void measureSpace(int) {}")
    fixture = replace_once(fixture, "!p.resource_valid(p.context, 11, 1) &&",
                           "(history->source.owner || !p.resource_valid(p.context, 11, 1)) &&")
    fixture = replace_once(fixture, "scene.command_count == 11", "(scene.command_count == 2 || scene.command_count == 4)")
    fixture = replace_once(fixture, "bool standalone)", "bool standalone = true)")
    fixture = replace_once(fixture, "assert(!receipt.source.owner && !receipt.source.replay);",
                           "if (!standalone) assert(!receipt.source.owner);")
    fixture = replace_once(fixture, "struct ListBandPresentation {", """struct ListBandPresentation {
      using Freeze = bool (*)(void*, ListBandPresentation&, const XpUiCommand&, XpUiRect);
      """)
    fixture = replace_once(fixture, "void*, void*, DetachedRows* out", "PresentationSource::Use use, void* ctx, DetachedRows* out")
    fixture = replace_once(fixture, 'note("deliver");', 'if (use) { PresentationRows rows{}; use(ctx, rows); return true; }')
    fixture = replace_once(fixture, '  static XpUiRect inside', '''
      XpUiCommand* homeTitle = nullptr;
      void record(Receipt& r) { history = &r; }
      bool install() { return true; }
      static XpUiRect inside''')
    fixture = replace_once(fixture, "auto presentationSource() const", """
      bool isSdCardFont(int) { return scenario != "builtin"; }
      void forgetPresentation(const PresentationSource* p) { assert(p == current); current = nullptr; }
      void publishPresentation(const PresentationSource* p) { current = p; }
      auto presentationSource() const""")
    fixture = replace_once(fixture, "assert(b == ROM);\n    note(b);", "assert((!b || b == ROM) && back);")
    fixture = replace_once(fixture, "assert(n == 3 && !data[1] && !data[n]);",
                           "assert(modules == 21 && n == 56 && data[0] == 3 && data[n-1] == 9);")
    return fixture


def build(work):
    fixture_text = fixture(work)
    # A subscriber may leave a transient overlay on the displayed root.
    renderer = (ROOT / "lib/GfxRenderer/GfxRenderer.h").read_text()
    fixture_text = replace_once(fixture_text, "assert(p == current);", "assert(p == presentationSource());")
    fixture_text = replace_once(fixture_text, "auto presentationSource() const { return current; }",
                                "auto displayedSource() const { return current; }\n" +
                                definition(renderer, "const PresentationSource* presentationSource() const").replace("lastSource", "current"))
    source = ROOT / "src/components"
    simple = (source / "SimpleScreenPresentation.cpp").read_text()
    qr = (source.parent / "util/QrUtils.cpp").read_text()
    (work / "qr.inc").write_text("\n".join(
        definition(qr, "bool QrUtils::" + name + "(").replace("bool QrUtils::", "bool ")
        for name in ("makeModules", "freeze", "freezeForReplay")))
    (work / "fixture.inc").write_text(fixture_text)
    transfer = (source / "TransferPresentation.cpp").read_text()
    # Keep the real QR and text freeze paths. The display double does not rasterize custom stamps.
    transfer = transfer[transfer.index("namespace {"):transfer.rindex("#endif")]
    transfer = replace_once(transfer, "static_assert(sizeof(Labels) == 92 && offsetof(Labels, calibre) == 88);", "")
    transfer = replace_once(transfer, definition(transfer, "bool stamp("),
                            "bool stamp(GfxRenderer&, ListBandPresentation&, const XpUiCommand&, XpUiRect, "
                            "const SleepListLeaf&) { abort(); }")
    sleep = (source.parent / "activities/boot_sleep/SleepRows.cpp").read_text()
    (work / "transfer.inc").write_text(transfer + definition(sleep, 'extern "C" bool xp_native_sleep_capture('))
    menu = (source / "MenuPresentation.cpp").read_text()
    # Title cache keys are RV32 translation pointers.
    menu = replace_once(menu, "reinterpret_cast<uintptr_t>(tr(STR_SETTINGS_TITLE))",
                        "static_cast<uint32_t>(reinterpret_cast<uintptr_t>(tr(STR_SETTINGS_TITLE)))")
    (work / "menu.inc").write_text("\n".join([
        definition(menu, "struct MenuRows {") + ";",
        definition(menu, "MenuRows* menuRows("), definition(menu, "void* recordMenu("), definition(menu, "bool deliverMenu("),
        definition(menu, 'extern "C" void xp_native_join_network_handoff('),
        definition(menu, 'extern "C" void xp_native_menu_forget(')]))
    (work / "simple.inc").write_text("\n".join([
        *(definition(simple, "struct " + name + " ") + ";" for name in
          ("SimpleDelivery", "SimpleBinding", "CrashRecord", "StartupBands", "QrLabels")),
        definition(simple, "void* prepareStartupBands("), definition(simple, "void deliverMessage("),
        definition(simple, "bool describeQr("), definition(simple, "void deliverQr("),
        definition(simple, 'extern "C" bool xp_native_simple_current('),
        "void finishCrash(SimpleBands* owner) {", definition(simple, "if (owner->headerId == XP_UI_BOOT_HEADER)"), "}"]))
    rust = ROOT / "rust/crates"
    replay = (rust / "xp-ffi/src/app/startup/replay.rs").read_text()
    # The host receipt has 64-bit pointers. Firmware checks both RV32 layouts.
    replay = replace_once(replay, "[MaybeUninit<u32>; 13]", "[MaybeUninit<u64>; 9]")
    replay = replay[:replay.index("const _: ()")] + replay[replay.index('extern "C" {'):]
    (work / "replay.rs").write_text(replay)
    (work / "menu.rs").write_text((rust / "xp-ffi/src/app/startup/replay/menu.rs").read_text())
    (work / "dialog.rs").write_text("// p25 runs the dialog record.\n")
    paint = rust / "xp-ffi/src/app/transfer/paint"
    (work / "transfer.rs").write_text((paint / "replay.rs").read_text())
    labels = (paint.with_suffix(".rs")).read_text()
    labels = labels[labels.index("#[repr(C)]"):labels.index("pub(super) struct Frame")]
    (work / "labels.rs").write_text(labels)
    (work / "scene.rs").write_text((rust / "xp-ui/src/scene.rs").read_text())
    (work / "app").mkdir()
    (work / "probe.rs").write_text((HERE / "probe.rs").read_text())
    lib = work / "probe.a"
    subprocess.run(["rustc", "--edition=2021", "--crate-type=staticlib", "-C", "panic=abort",
                    work / "probe.rs", "-o", lib], check=True, cwd=ROOT / "rust")
    exe = work / "probe"
    subprocess.run([os.environ.get("CXX", "c++"), "-std=c++20", "-DFREEINK_DEVICE_X3=1",
                    "-I", ROOT / "lib/GfxRenderer", "-I", ROOT / "rust/crates/xp-ffi/include",
                    "-I", ROOT / "freeink-sdk/libs/ui/FreeInkUI/include", "-I", work, "-I", H9,
                    HERE / "Screens.cpp", lib, "-ldl", "-pthread", "-o", exe], check=True)
    subprocess.run([exe], check=True, timeout=10)


if __name__ == "__main__":
    with TemporaryDirectory() as directory:
        build(Path(directory))
