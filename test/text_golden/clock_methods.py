"""Compile the clock row and header sampling paths with a deterministic RTC."""
from pathlib import Path
import sys

root, output = map(Path, sys.argv[1:])
sys.path.insert(0, str(root / "test"))
from theme_oracle import theme as parent_theme
sys.path.insert(0, str(root / "test/reader_lifecycle"))
from extract import definition

theme = parent_theme("BaseTheme.cpp")
services = (root / "src/activities/RustHeader.cpp").read_text()
output.with_name("header_services.inc").write_text(services[services.index("const XpHeaderServices XP_HEADER_SERVICES"):services.rindex("#endif")])
parts = [definition(theme, "bool BaseTheme::buttonHintsHidden(").replace("BaseTheme::", "")]
for signature in ("int headerBandTopShift(", "int BaseTheme::headerStatusInset(", "void BaseTheme::applyHeaderStatus(",
                  "freeink::ui::Rect BaseTheme::headerBand(", "static inline freeink::ui::Rect configureHeader(", "freeink::ui::Rect BaseTheme::prepareHeader("):
    parts.append(definition(theme, signature))
parts += [definition(theme, "void BaseTheme::drawHintLabel(").replace("BaseTheme::", ""),
          definition(theme, "void BaseTheme::drawButtonHints(").replace("BaseTheme::drawButtonHints", "drawBaseHints").replace(") const {", ") {")]
for method in ("drawHelpText", "drawSubHeader"):
    body = definition(theme, "void BaseTheme::" + method + "(")
    parts.append(body.replace("BaseTheme::", "").replace(") const {", ") {"))
theme_footers = [definition(theme, "Rect BaseTheme::popupBounds("),
                 definition(theme, "void BaseTheme::paintPopup(")]
for folder, theme_type in (("lyra", "LyraTheme"), ("roundedraff", "RoundedRaffTheme")):
    source = parent_theme(f"{folder}/{theme_type}.cpp")
    signatures = ["void " + theme_type + "::drawButtonHints("]
    if theme_type == "LyraTheme":
        signatures.append("void LyraTheme::drawSubHeader(")
    for signature in signatures:
        body = definition(source, signature).replace(theme_type + "::draw", theme_type + "Draw")
        theme_footers.append(body.replace(") const {", ") {"))
# Overload just the frozen captions for a renderer that records the actual cuts.
captions = [body.replace("const GfxRenderer& renderer", "const CaptionRenderer& renderer")
            for body in parts + theme_footers if body.startswith((
                "void drawHelpText(", "void drawSubHeader(", "void LyraThemeDrawSubHeader("))]
assert len(captions) == 3
sides = []
for name, src in (("BaseTheme", theme), ("LyraTheme", parent_theme("lyra/LyraTheme.cpp"))):
    body = definition(src, f"void {name}::drawSideButtonHints(")
    sides.append(body.replace("::drawSideButtonHints", "Sides").replace(") const {", ") {")
                 .replace("gpio.hasEdgeSideButtons()", "sideEdge"))
output.with_name("side_methods.inc").write_text("\n".join(sides))
output.with_name("caption_methods.inc").write_text("\n\n".join(captions) + "\n")
output.with_name("theme_footers.inc").write_text("\n\n".join(theme_footers) + "\n")
output.write_text("\n\n".join(parts) + "\n")
# Preserve the production presentation type and methods; the host supplies its board theme and sensors.
components = root / "src/components"
tokens = definition((components / "UIThemeTokens.h").read_text(), "inline freeink::ui::ThemeTokens uiThemeTokens(int16_t")
cover = definition((components / "themes/BaseTheme.cpp").read_text(), "void BaseTheme::drawCoverPlaceholder(")
output.with_name("family_methods.inc").write_text(
    tokens.replace("BoardConfig::hasTouch()", "gpio.hasTouch()") + "\n" + cover + "\n")
header = (components / "SimpleScreenPresentation.h").read_text()
source = (components / "SimpleScreenPresentation.cpp").read_text()
methods = source[source.index("SimpleScreenPresentation::SimpleScreenPresentation("):source.index("#if FREEINK_DEVICE_X3\n#include <I18n.h>")]
output.with_name("presentation_methods.inc").write_text(definition(header, "class SimpleScreenPresentation {").replace("std::unique_ptr<", "Tracked<") + ";\n" + methods)

# The tests inject allocation and comparison faults at the leaves of the live
# owner methods. The renderer and panel use the current fixture's hardware.
owner = source[source.index("namespace {", source.index("extern MappedInputManager")):]
owner = owner[:owner.index("#if FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3")]
owner = owner[:owner.rindex("#endif")]
# The last native release owner and its screen dispatch stay the pixel oracle of the Rust screens.
recorder = root / "test/replay_ownership/reference/recorder/components"
release = (recorder / "SimpleBands.cpp").read_text()
release = release[release.index("struct SimpleBands {"):release.rindex("#endif")]
release = "namespace {\n" + release
release = release.replace("QrUtils::freeze(frame, renderer,", "QrUtils::freeze(frame, *fixtureRenderer,")
release = release.replace("makeUniqueNoThrow<SimpleBands>(renderer,", "makeUniqueNoThrow<SimpleBands>(*fixtureRenderer,")
release = release.replace("getHeaderRect(renderer,", "getHeaderRect(*fixtureRenderer,")
release = release.replace("renderer.getFontMap()", "fixtureRenderer->getFontMap()")
output.with_name("release_simple.inc").write_text(release)
screen_header = (recorder / "ScreenHeaderBands.cpp").read_text()
output.with_name("screen_header.inc").write_text(screen_header[screen_header.index("const HeaderSample& ListBandPresentation::headerSample("):screen_header.rindex("#endif")])
leaves = (components / "ListLeaves.cpp").read_text()
physical = leaves[leaves.index("struct HeaderMeasures"):leaves.index("// The render lock")]
# FrontPixels exercises the X3 image recorder for the three Library actions.
guard = "#if FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3\n    if (record)"
assert physical.count(guard) == 1
physical = physical.replace(guard, "#if defined(DRAW_HEADER_ICONS) || " + guard[4:])
output.with_name("passive_metrics.inc").write_text(physical)
output.with_name("list_leaves.inc").write_text(Path(__file__).with_name("ListLeaves.inc").read_text())
owner = owner.replace("makeUniqueNoThrow<RustScreenPresentation>(renderer,", "makeUniqueNoThrow<RustScreenPresentation>(*fixtureRenderer,")
for sig in ("void* xp_native_simple_screen", "void xp_native_simple_chrome", "void xp_native_simple_release",
            "uint8_t xp_native_simple_next_band"):
    owner = owner.replace(sig, 'extern "C" ' + sig)
owner = owner.replace("delete presentation;", "RecordedDelete<RustScreenPresentation>{}(presentation);")
activities = root / "src/activities"
adapter = (activities / "RustActivityAdapter.cpp").read_text()
publication = "\n".join(definition(adapter, sig) for sig in (
    "void RustActivityAdapter::finishPaintedScene(", "void RustActivityAdapter::publishRustScene(",
    "void RustActivityAdapter::rejectRustScene("))
owner += "\n" + publication + "\n" + "\n".join(definition(adapter, sig) for sig in (
    "bool RustActivityAdapter::paintRustScene(", "void RustActivityAdapter::render("))
owner += "\n" + definition((root / "test/ui_settings/native_oracle/SettingsUiActivity.cpp.txt").read_text(),
                           "void SettingsUiActivity::render(")
output.with_name("simple_owners.inc").write_text(owner)
output.with_name("splash_owner.inc").write_text(publication + "\n")

sys.path.insert(0, str(root / "test/keyboard_oracle"))
from layout_instrument import bindings
keys = (activities / "util/KeyboardEntryActivity.cpp").read_text()
key_method = definition(keys, "const XpKeyboardAssets XP_KEYBOARD_ASSETS") + ";"
side_hints = definition(theme, "void BaseTheme::drawSideButtonHints(")
side_hints = side_hints.replace("BaseTheme::drawSideButtonHints", "drawSideButtonHints").replace(") const {", ") {")
side_hints = side_hints.replace("gpio.hasTouch()", "false").replace("gpio.hasEdgeSideButtons()", "true")
output.with_name("app_keyboard.inc").write_text(
    bindings(root) + "\n" + key_method + "\n" + side_hints + "\n")
