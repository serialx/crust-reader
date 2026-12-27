"""Bind the shipping sensor and mapping leaves to the pixel fixture's HAL."""
from pathlib import Path
import sys

root, out = map(Path, sys.argv[1:])
sys.path.insert(0, str(root / "test/reader_lifecycle"))
from extract import definition

app = (root / "src/activities/RustAppResources.cpp").read_text()
leaves = (root / "src/components/ListLeaves.cpp").read_text()
out.write_text("\n".join([
    definition((root / "src/activities/settings/TextSettingsStorage.cpp").read_text(),
               "freeink::ui::Rect textSafeRect("),
    definition((root / "src/components/UiAppHelpers.h").read_text(),
               "inline freeink::ui::GfxRendererTarget makeUiTarget(").replace(
        "BoardConfig::hasTouch()", "gpio.touch"),
    definition(app, "static void sampleButtonHints("),
    leaves[leaves.index("struct HeaderMeasures"):leaves.index("// The render lock")].replace(
        "#if FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3", "#if defined(XP_HOME_BAND_TEST)"),
    definition(leaves, 'extern "C" void xp_native_list_status('),
    definition(leaves, 'extern "C" uint8_t xp_native_list_style('),
    definition(leaves, 'extern "C" void xp_native_list_scope_begin('),
    definition(leaves, 'extern "C" void xp_native_list_scope_end('),
]))


# Bind only the two cover entry points. An empty path must never open a decoder.
details = (root / "src/activities/util/DetailsRaster.cpp").read_text()
# PN1 retired the recorded placeholder. Keep its pre-port call as the oracle.
recorded = (root / "test/home1/frozen/DetailsSurface.cpp").read_text()
sys.path.insert(0, str(root / "test"))
from theme_oracle import theme as parent_theme
theme = parent_theme("BaseTheme.cpp")
buffered = definition(details, "void Surface::draw(")
cover = buffered[buffered.index("case Cover:"):buffered.index("case Html:")]
out.with_name("draw_cover.inc").write_text("\n".join([
    definition(theme, "void BaseTheme::drawCoverPlaceholder("),
    "namespace draw::details {",
    "static void buffered(XpUiRect box) { XpUiCommand c{}; c.rect = box;",
    "Rect r(box.x, box.y, box.w, box.h); std::string cover; enum { Cover }; switch (Cover) {",
    cover, "}}",
    definition(recorded, 'extern "C" void xp_native_details_placeholder('),
    "}",
]))
