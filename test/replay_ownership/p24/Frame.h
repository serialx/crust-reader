// The shipping list frame over drawing plans that only remember what was drawn.
#include <themes/BaseTheme.h>

#include <atomic>
#include <climits>
#include <optional>
#include <span>

#define LOG_ERR(...) ((void)0)
#define LOG_INF(...) ((void)0)
constexpr int UI_12_FONT_ID = 12, bandRows = residentpanel::bandRows;
inline std::atomic<uint32_t> fontTableGeneration{1};
inline bool esp_ptr_in_drom(const char*) { return true; }
void* operator new(size_t, const std::nothrow_t&) noexcept;

struct XpUiPlan {
  bool clear = false;
  uint32_t drawn = 0;
  void draw(uint32_t kind, uint32_t value) { drawn = hash(hash(drawn, kind), value); }
};
XpUiPlan* xp_ui_plan_create(uint16_t, uint16_t, size_t) { return makeUniqueNoThrow<XpUiPlan>().release(); }
void xp_ui_plan_drop(XpUiPlan* p) { delete p; }
bool xp_ui_plan_ready(const XpUiPlan*) { return true; }
size_t xp_ui_plan_bytes(const XpUiPlan*) { return 16; }
uint32_t xp_ui_plan_signature(const XpUiPlan* p, uint32_t seed) { return hash(seed, p->drawn); }
bool xp_ui_plan_replay(const XpUiPlan* p, const XpGlyphTarget* t) {
  if (p->clear) memset(t->buffer, 255, t->bufferLen);
  auto* out = t->buffer;
  const uint32_t length = t->bufferLen, drawn = p->drawn;
  for (uint32_t i = 0; i < length; ++i) out[i] = out[i] * 31 + drawn;
  return true;
}
bool xp_ui_plan_scene(XpUiPlan* plan, const XpUiScene* scene, uint8_t, XpGlyphClip, const XpUiRecorder* recorder,
                      bool*) {
  for (unsigned i = 0; i < scene->command_count; ++i) {
    const auto& c = scene->commands[i];
    if (c.kind == XP_UI_CLEAR)
      plan->clear = true;
    else if (!recorder->valid(recorder->context, c.resource, c.generation) ||
             !recorder->resource(recorder->context, plan, &c, c.rect, nullptr, 0))
      return false;
  }
  return !fails(counts.frame, script.frame);
}
bool xp_font_files_begin(const XpLoadedFonts*) { return true; }
void xp_font_files_cancel(const XpLoadedFonts*) {}
bool xp_font_screen_scan_pixels(const XpLoadedFonts*) { return true; }
bool xp_font_screen_pin_resident(const XpLoadedFonts*) { return !fails(counts.popup, script.popup, script.popups); }
bool xp_font_screen_end(const XpLoadedFonts*) { return true; }
bool xp_font_screen_page_pixels(const XpLoadedFonts*, int32_t, const char*, uint8_t) { return true; }
XpScreenPixels xp_font_screen_load_pixels(const XpLoadedFonts*, uint8_t, XpUiPlan* plan) {
  return plan ? XP_FONT_SCREEN_BOUND : XP_FONT_SCREEN_FAILED;
}

// The box follows the text and the orientation. Script 8 moves it between two measurements.
Rect BaseTheme::popupBounds(const GfxRenderer&, const char* text) {
  return Rect{int(8 + script.orientation + (script.feed == 8 && ++counts.measure > 2)), 40, int(strlen(text)) * 8, 24};
}
void BaseTheme::paintPopup(const GfxRenderer& r, const char* text, const Rect& box) {
  for (; *text; ++text) r.plan->draw('M', *text);
  r.plan->draw('X', box.x);
}
Rect BaseTheme::paintPopupProgress(const GfxRenderer& r, const Rect& box, int value) {
  r.plan->draw('P', value);
  return box;
}

// The element count before a new[] block takes 8 bytes on Linux and 16 on Apple arm64.
// Record the size of the C3: a 4-byte count and 4-byte pointers.
template <class Plans>
std::unique_ptr<Plans> planSlots(unsigned length) {
  recorded = 4 + 4 * length;
  return makeUniqueNoThrow<Plans>(length);
}

// The viewer has no option popup, saved dialog, header or chapter cut.
class OptionPopup {
 public:
  void paintFrozen(GfxRenderer&, int) const { abort(); }
  void paintFrozenDialog(GfxRenderer&, int) const { abort(); }
  void publishGeometry() const { abort(); }
};
class SavedOptionDialog {
 public:
  void paint(GfxRenderer&, int, bool = true) const { abort(); }
};
struct XpChapterCuts {
  uint32_t generation;
};
struct RowCuts {
  void invalidate() { abort(); }
};
struct StatusPreviewSample;
namespace freeink {
struct Icon;
}
namespace MappedInputManager {
struct Labels;
}
#include "frame.inc"
void ListBandPresentation::includeHeaderMetrics() { abort(); }
bool ListBandPresentation::text(const XpUiCommand&, XpUiRect, const char*) { abort(); }
bool ListBandPresentation::listWindow(WindowScreen, void*, const XpUiPlan*) { abort(); }
