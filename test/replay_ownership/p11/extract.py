"""Join the real Text Settings callbacks and presenter to H5's instrumented recorder."""
from pathlib import Path
import runpy
import sys

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[2]
sys.path.insert(0, str(ROOT / "test/reader_lifecycle"))
from test_popup_resource import definition, replace_once

h5 = HERE.parent / "h5"
runpy.run_path(str(h5 / "extract.py"))
fixture = (h5 / "Fixture.h").read_text()
fixture = replace_once(fixture, "define xp_ui_plan_scene record", "define xp_ui_plan_scene ::record")
fixture = replace_once(fixture, "struct GfxRenderer {", """struct GfxRenderer {
    int getOrientation() const { return 1; }
    void* getFontCacheManager() const { return nullptr; }
    const PresentationSource* current = nullptr;
    void publishPresentation(const PresentationSource* p) { current = p; }
    auto presentationSource() const { return current; }""")
fixture = replace_once(fixture, "struct ListBandPresentation {",
                       'struct ListBandPresentation {\n#include "List.inc"')
fixture = replace_once(fixture, "XpUiRect, Release);", "XpUiRect, Release = nullptr);")
Path("fixture.inc").write_text(fixture)
src = ROOT / "src/activities/settings"
header = (src / "TextSettingsBands.h").read_text()
cpp = (src / "TextSettingsBands.cpp").read_text()
# Match the host receipt prefix in the two languages. Production checks RV32.
cpp = replace_once(cpp, "sizeof(Receipt) == 52 && alignof(Receipt) == 4", "sizeof(Receipt) == 72")
Path("bands.inc").write_text(header[header.index("PreviewLayout& previewLayout"):header.rindex("#endif")] +
                             cpp[cpp.index("namespace textsettings {"):cpp.rindex("#endif")])

rust = ROOT / "rust/crates"
view = rust / "xp-ffi/src/app/epub/children/text/view"
source = view.with_suffix(".rs").read_text()
replay = (view / "replay.rs").read_text()
replay = replace_once(replay, "[MaybeUninit<u32>; 13]", "[MaybeUninit<u64>; 9]")
replay = replay[:replay.index("const _: ()")] + replay[replay.index('extern "C" {'):]
Path("text").mkdir(exist_ok=True)
Path("replay.rs").write_text(replay)
Path("owner.rs").write_text("impl Owner {\n" + definition(source, "fn paint(") + "\n" +
    definition(source, "pub(super) fn forget(").replace('#[cfg(all(feature = "display-uc8253", target_os = "none"))]', '') +
    "}\n" + "\n".join(definition(source, 'unsafe extern "C" fn ' + fn + '(')
                     for fn in ("publish", "valid", "band_label")))
Path("commands.rs").write_text((rust / "xp-ui/src/scene.rs").read_text())
Path("probe.rs").write_text((HERE / "probe.rs").read_text())
