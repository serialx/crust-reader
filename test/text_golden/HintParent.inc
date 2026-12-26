// Frozen at befe274d4. The fixture supplies the hardware mapping, translations and theme.
namespace parent {
struct MappedInputManager {
  const uint8_t* order;
  bool swapped;
  struct Labels {
    const char *btn1, *btn2, *btn3, *btn4;
  };
  bool isNavDirectionSwapped() const { return swapped; }
  Labels mapFrontLabels(const char* a, const char* b, const char* c, const char* d) const {
    const char* values[] = {a, b, c, d};
    return {values[order[0]], values[order[1]], values[order[2]], values[order[3]]};
  }
  Labels mapLabels(const char*, const char*, const char*, const char*) const;
} mappedInputManager;
struct {
  decltype(&drawBaseHints) drawButtonHints;
} GUI;

MappedInputManager::Labels MappedInputManager::mapLabels(const char* back, const char* confirm, const char* previous,
                                                         const char* next) const {
  // Swap previous/next labels to match the page turn direction swap in INVERTED and LANDSCAPE_CCW.
  const bool swapLabels = isNavDirectionSwapped();
  const char* leftLabel = swapLabels ? next : previous;
  const char* rightLabel = swapLabels ? previous : next;

  return mapFrontLabels(back, confirm, leftLabel, rightLabel);
}
const char* text(XpAppText value) { return value.len ? reinterpret_cast<const char*>(value.data) : ""; }
void drawReaderUtilityFooter(GfxRenderer& renderer, const MappedInputManager& input, XpUiRect clip,
                             const XpAppText* labels) {
  const auto old = renderer.getClipRect();
  const int w = renderer.getScreenWidth(), h = renderer.getScreenHeight();
  // Utility hints draw in portrait coordinates over a rotated reader.
  switch (renderer.getOrientation()) {
    case GfxRenderer::Portrait:
      break;
    case GfxRenderer::LandscapeClockwise:
      clip = {clip.y, static_cast<int16_t>(w - clip.x - clip.w), clip.h, clip.w};
      break;
    case GfxRenderer::PortraitInverted:
      clip = {static_cast<int16_t>(w - clip.x - clip.w), static_cast<int16_t>(h - clip.y - clip.h), clip.w, clip.h};
      break;
    case GfxRenderer::LandscapeCounterClockwise:
      clip = {static_cast<int16_t>(h - clip.y - clip.h), clip.x, clip.h, clip.w};
      break;
  }
  renderer.setClipRect(clip.x, clip.y, clip.w, clip.h);
  const auto mapped = input.mapLabels(text(labels[0]), text(labels[1]), text(labels[2]), text(labels[3]));
  GUI.drawButtonHints(renderer, mapped.btn1, mapped.btn2, mapped.btn3, mapped.btn4);
  renderer.setClipRect(old[0], old[1], old[2], old[3]);
}
enum String { STR_BACK, STR_SET_SLEEP_COVER };
const char* tr(String key) { return key == STR_BACK ? "Back" : "Set sleep cover"; }
void drawImageHints(GfxRenderer& renderer, uint8_t flags) {
  const auto labels = mappedInputManager.mapLabels(tr(STR_BACK), flags & 1 ? tr(STR_SET_SLEEP_COVER) : "",
                                                   flags & 2 ? "<" : "", flags & 4 ? ">" : "");
  GUI.drawButtonHints(renderer, labels.btn1, labels.btn2, labels.btn3, labels.btn4);
}
// Check the same eight-byte edge that captureHints keeps. Return false on a ninth-byte spill.
bool edge(const HalDisplay& panel) {
  const auto stride = panel.getDisplayWidthBytes();
  for (int row = 0; row < panel.getDisplayHeight(); ++row) {
    const auto* begin = panel.pixels.data() + row * stride;
    if (!std::all_of(begin, begin + stride - 8, [](uint8_t b) { return b == 0x69; })) return false;
  }
  return true;
}
}  // namespace parent
