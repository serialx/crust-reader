#include "UiPlanMetrics.h"

#if (FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3 && XP_FBF_COMPARE) || defined(XP_HOME_BAND_TEST)
#include <Memory.h>
#include <PreparedTextLines.h>

std::unique_ptr<char[]> UiPlanMetrics::fitTitle(const GfxRenderer& renderer, int font, const char* text, int width,
                                                uint8_t style) {
  if (!text || !*text || width <= 0 || !renderer.recordingPlan() || !renderer.isSdCardFont(font)) return {};
  struct Probe {
    XpNativeProvider provider;
    int font, limit;
    uint8_t style;
    size_t end = 0;
    bool first = true;
  } probe{renderer.textProvider(), font, width, style};
  const auto measure = [](void* raw, const char* line) {
    auto& p = *static_cast<Probe*>(raw);
    size_t end;
    const int result = xp_native_title_width(&p.provider, p.font, reinterpret_cast<const uint8_t*>(line), strlen(line),
                                             p.style, p.limit, &end);
    if (p.first) p.end = end;
    p.first = false;
    return result;
  };
  const size_t length = strlen(text);
  const size_t capacity = PreparedTextLines::capacity(length, 1);
  auto line = makeUniqueNoThrow<char[]>(capacity);
  size_t count = 0;
  if (!line || !PreparedTextLines::emit(text, width, 1, false, measure, &probe, line.get(), capacity, count)) return {};
  const size_t bytes = strlen(line.get());
  // The ellipsis can displace a glyph before the first one that overflows.
  if (bytes >= 3 && strcmp(line.get(), text) && probe.end > bytes - 3 && probe.end <= length) {
    const auto start = bytes - 3;
    char edge[9];
    size_t end = start;
    for (int i = 0; i < 2 && end < probe.end; ++i) {
      ++end;
      while (end < probe.end && (text[end] & 0xc0) == 0x80) ++end;
    }
    if (end - start < sizeof(edge)) {
      memcpy(edge, text + start, end - start);
      edge[end - start] = 0;
      xp_font_screen_page_pixels(renderer.getFontMap().raw(), font, edge, 1 << style);
    }
  }
  return line;
}
#endif
