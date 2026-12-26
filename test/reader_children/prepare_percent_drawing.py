"""Compose the frozen Percent drawing methods with the real renderer and SDK."""
from pathlib import Path
import sys
import re
import json
import hashlib

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "reader_lifecycle"))
from extract import definition

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "test/reader_children"))
from oracle_sources import native_text
sys.path.insert(0, str(ROOT / "test"))
from theme_oracle import declarations, parent, theme
sys.path.insert(0, str(ROOT / "scripts"))
from gen_i18n import generate_keys_header, load_translations


def read(name):
    return native_text(name)


slider = read("src/components/UiSliderDialog.h")
# c62f24c5 adds the keypad hint only for the reader. Keep the shared interval oracle unchanged.
slider = slider.replace("capLh * 2 + theme.spaceSm", "capLh * (readerHint ? 3 : 2) + theme.spaceSm * (readerHint ? 2 : 1)")
slider = slider.replace("if (spec.hintLine2)", """if (readerHint)
      screen.target().text(fui::Rect{band.x, static_cast<int16_t>(hintY + 2*(capLh + theme.spaceSm)), band.width, capLh},
                           "Hold Select for keypad", hint);
    if (spec.hintLine2)""")
helpers = re.sub(r"refreshSharedUiThemeTokens\(\s+", "refreshSharedUiThemeTokens(", read("src/components/UiAppHelpers.h"))
oracle = ROOT / "test/ui_utility/native_oracle"
entry = next(e for e in json.loads((oracle / "manifest.json").read_text())["inputs"]
             if e["file"] == "UtilityActivity.cpp.txt")
frozen = (oracle / entry["file"]).read_bytes()
assert len(frozen) == entry["bytes"] and hashlib.sha256(frozen).hexdigest() == entry["sha256"]
utility = frozen.decode()
sample = utility[utility.index("  const auto& m = UITheme::getInstance().getMetrics();"):]
sample = sample[:sample.index("  utilityLayout(l);")] + "  return l;\n"
definitions = [
    definition(read("src/components/UIThemeTokens.h"), "inline freeink::ui::ThemeTokens uiThemeTokens(int16_t"),
    definition(read("src/components/UIThemeTokens.h"), "inline freeink::ui::ThemeTokens uiThemeTokens(const"),
    definition(helpers, "inline std::atomic<const freeink::ui::ThemeTokens*>& sharedUiThemeCell("),
    definition(helpers, "inline const freeink::ui::ThemeTokens& refreshSharedUiThemeTokens(int16_t"),
    definition(helpers, "inline const freeink::ui::ThemeTokens& refreshSharedUiThemeTokens(const"),
    definition(helpers, "inline freeink::ui::GfxRendererTarget makeUiTarget("),
    definition(slider, "struct UiSliderDialogSpec {") + ";",
    definition(slider, "inline void buildSliderDialogScreen("),
    definition(read("src/activities/reader/EpubReaderPercentSelectionActivity.cpp"),
               "void EpubReaderPercentSelectionActivity::buildPercentScreen("),
    *[definition(read("src/activities/reader/EpubReaderPercentSelectionActivity.cpp"), signature) for signature in (
        "void EpubReaderPercentSelectionActivity::setPercent(",
        "void EpubReaderPercentSelectionActivity::onSliderEvent(",
    )],
    "XpUiUtilityLayout sampleLayout(GfxRenderer& renderer, const MappedInputManager& mappedInput) {\n"
    + sample + "}",
]
base = theme("BaseTheme.cpp")
definitions.append("constexpr int HEADER_STATUS_TOP = 10, HEADER_STATUS_HEIGHT = 20, HEADER_STATUS_EDGE_INSET = 22;")
for signature in ("bool BaseTheme::buttonHintsHidden(", "int headerBandTopShift(", "void BaseTheme::drawHintLabel(", "int BaseTheme::headerStatusInset(",
                  "void BaseTheme::applyHeaderStatus(", "freeink::ui::Rect BaseTheme::headerBand(",
                  "static inline freeink::ui::Rect configureHeader("):
    definitions.append(definition(base, signature).replace("BaseTheme::", ""))
for path, owner, method, renamed in (
    ("components/themes/BaseTheme.cpp", "BaseTheme", "drawHeader", "nativeHeader"),
    ("components/themes/BaseTheme.cpp", "BaseTheme", "drawButtonHints", "nativeBaseHints"),
    ("components/themes/lyra/LyraTheme.cpp", "LyraTheme", "drawButtonHints", "nativeLyraHints"),
    ("components/themes/roundedraff/RoundedRaffTheme.cpp", "RoundedRaffTheme", "drawButtonHints", "nativeRoundedHints"),
):
    body = definition(parent(path), "void " + owner + "::" + method + "(")
    body = body.replace(owner + "::" + method, renamed)
    definitions.append(re.sub(r"\)\s+const\s*\{", ") {", body, count=1))
definitions.append("""
void Gui::drawHeader(const GfxRenderer& renderer, Rect rect, const char* title, const char* subtitle, bool enabled) {
  header = rect; back = enabled;
  nativeHeader(renderer, rect, title, subtitle, enabled);
}
void Gui::drawButtonHints(GfxRenderer& renderer, const char* a, const char* b, const char* c, const char* d) {
  footerClip = renderer.getClipRect();
  switch (nativeTheme) {
    case 0: nativeBaseHints(renderer, a,b,c,d); break;
    case 1: nativeRoundedHints(renderer, a,b,c,d); break;
    case 2: nativeLyraHints(renderer, a,b,c,d); break;
    default: std::abort();
  }
}
""")
# Route the static header through the recording adapter for the frozen theme.
physical = read("src/activities/reader/RustReaderDrawing.cpp").replace("BaseTheme::drawHeader(", "GUI.drawHeader(")
definitions.append("""
struct UtilityActivity {
  enum { Footer = 1001 };
  GfxRenderer& renderer;
  bool utilityResourceValid(uint32_t handle) { return handle == Footer; }
  void utilityResource(const XpUiCommand& command) {
    assert(command.resource == Footer);
    GUI.drawButtonHints(renderer, "four", "three", "two", "one");
  }
  XpUiPaint rustResources();
};
""")
definitions.append(definition(utility, "XpUiPaint UtilityActivity::rustResources("))
oracle = ROOT / "test/ui_runtime/native_oracle"
entry = next(e for e in json.loads((oracle / "manifest.json").read_text())["snapshots"]
             if e["file"] == "ReaderThemeSampling.txt")
frozen = (oracle / entry["file"]).read_bytes()
assert len(frozen) == entry["bytes"] and hashlib.sha256(frozen).hexdigest() == entry["sha256"]
original = frozen.decode().replace("sampleReaderChromeTheme", "nativeReaderChromeTheme").replace(
    "sampleReaderChildTheme", "nativeReaderChildTheme")
definitions.extend([
    original,
    definition(physical, "void sampleReaderChildTheme("),
    # The live sampler supplies the body line height used for SDK spacing.
    definition((ROOT / "src/activities/reader/ReaderChromeListActivity.cpp").read_text(), "void sampleReaderChromeTheme("),
    definition(physical, "const char* text("),
    *[definition(physical, signature) for signature in (
        "void sampleUtilityFacts(",
        "void drawReaderHeader(", "void drawReaderUtilityFooter(",
        "void drawReaderToolbarIcon(", "void prewarmReaderRows(",
    )],
])
template = Path(__file__).with_name("percent_drawing.cpp.in").read_text()
output = Path(sys.argv[1])
# The host Rust archive uses all keys; the ignored firmware header may be stripped.
languages, names, tags, keys, *_ = load_translations(str(ROOT / "lib/I18n/translations"))
generate_keys_header(languages, names, tags, keys, str(output.with_name("percent_i18n_keys.h")))
template = template.replace("@THEME_HEADERS@", declarations())
output.write_text(template.replace("@DRAWING@", "\n".join(definitions)))
