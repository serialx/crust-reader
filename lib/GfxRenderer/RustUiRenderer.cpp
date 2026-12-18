#include <FreeInkUIGfxRenderer.h>

#include <algorithm>

#include "GfxRenderer.h"
#if XP_UI_PREPARED_TEXT
#include "PreparedScreenText.h"
#endif

#if FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3
#include <esp_memory_utils.h>

// The render lock lends the current label pass and plan. Only flash pixels can outlive recording.
struct AppTextFacts {
  bool (*prepared)(const GfxRenderer*);
  XpUiPlan* (*plan)(const GfxRenderer*);
  bool (*flash)(const uint8_t*);
};
extern "C" const AppTextFacts XP_APP_TEXT_FACTS{
    [](const GfxRenderer* renderer) { return PreparedScreenText::preparingOrReplaying(*renderer); },
    [](const GfxRenderer* renderer) { return renderer->currentPlan(); },
    [](const uint8_t* pixels) { return esp_ptr_in_drom(pixels); }};
#endif

void GfxRenderer::drawUiText(const XpUiCommand& command, XpUiRect clip, const char* text) const {
  const auto& renderer = *this;
  const auto previous = renderer.getClipRect();
  const int left = std::max(previous[0], static_cast<int>(clip.x));
  const int top = std::max(previous[1], static_cast<int>(clip.y));
  const int right = std::min(previous[0] + previous[2], clip.x + clip.w);
  const int bottom = std::min(previous[1] + previous[3], clip.y + clip.h);
  renderer.setClipRect(left, top, std::max(0, right - left), std::max(0, bottom - top));
#if XP_UI_PREPARED_TEXT
  if (PreparedScreenText::paint(renderer, command, text)) {
    renderer.setClipRect(previous[0], previous[1], previous[2], previous[3]);
    return;
  }
#endif
  if (command.max_lines == 0) {
    renderer.drawText(command.font, command.rect.x, command.rect.y, text, command.paint != 1,
                      static_cast<EpdFontFamily::Style>(command.style));
  } else {
    freeink::ui::GfxRendererTarget textTarget(renderer);
    textTarget.setFont(0, command.font);
    freeink::ui::TextStyle style;
    style.align = static_cast<freeink::ui::TextAlign>(command.align);
    style.color = command.paint == 1 ? freeink::ui::Color::White : freeink::ui::Color::Black;
    style.bold = (command.style & EpdFontFamily::BOLD) != 0;
    style.maxLines = command.max_lines;
    textTarget.text({command.rect.x, command.rect.y, command.rect.w, command.rect.h}, text, style);
  }
  renderer.setClipRect(previous[0], previous[1], previous[2], previous[3]);
}

XpUiPaint GfxRenderer::uiPaint() const {
  return {const_cast<GfxRenderer*>(this),
          [](void* p, const XpGlyphTarget* target) {
            if (target->strip) {
              memset(target->buffer, 0xff, target->stride * target->rows);
            } else {
              static_cast<GfxRenderer*>(p)->clearScreen();
            }
          },
          [](void* p, const XpGlyphTarget* target, const XpUiCommand* c, XpUiRect clip, const char* text) {
#if XP_UI_PREPARED_TEXT
            // Prepared hints replay in portrait, including over a rotated reader.
            if (c->kind == XP_UI_HINT_TEXT) {
              auto& renderer = *static_cast<GfxRenderer*>(p);
              const auto orientation = renderer.getOrientation();
              const auto old = renderer.getClipRect();
              const auto& bounds = target->clip;
              renderer.setOrientation(GfxRenderer::Portrait);
              renderer.setClipRect(bounds.left, bounds.top, bounds.right - bounds.left, bounds.bottom - bounds.top);
              const auto& r = c->rect;
              if (c->max_lines) {
                PreparedScreenText::native(renderer, c->font, text, r.w - 8, {r.x, r.y, r.w - 1, r.h});
              } else {
                PreparedScreenText::paint(renderer, *c, text);
              }
              renderer.setClipRect(old[0], old[1], old[2], old[3]);
              renderer.setOrientation(orientation);
              return;
            }
#endif
            static_cast<GfxRenderer*>(p)->drawUiText(*c, clip, text);
          },
          nullptr, nullptr};
}

#if (FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3) || defined(XP_HOME_BAND_TEST)
bool GfxRenderer::RecordScope::scene(const XpUiScene& source) const {
  const XpUiRecorder paint{
      const_cast<RecordScope*>(this),
      [](void* p, uint32_t handle, uint32_t generation) {
        const auto* bindings = static_cast<const RecordScope*>(p)->resources;
        return bindings && bindings->resource && bindings->valid &&
               bindings->valid(bindings->context, handle, generation);
      },
      [](void* p, XpUiPlan* plan, const XpUiCommand* command, XpUiRect clip, const uint8_t* text, size_t length) {
        const auto& scope = *static_cast<const RecordScope*>(p);
        if (command->kind == XP_UI_TEXT) {
          scope.renderer.drawUiText(*command, clip, reinterpret_cast<const char*>(text));
          return true;
        }
        const auto* bindings = scope.resources;
        return bindings && bindings->resource &&
               bindings->resource(bindings->context, plan, command, clip, text, length);
      }};
  return xp_ui_plan_scene(&plan, &source, renderer.orientation,
                          {renderer.clipLeft_, renderer.clipTop_, renderer.clipRight_, renderer.clipBottom_}, &paint,
                          nullptr);
}
#endif

bool GfxRenderer::drawUiScene(const XpUiScene& scene, const XpUiPaint* resources) const {
#if (FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3) || defined(XP_HOME_BAND_TEST)
  if (recordingPlan()) return recorder_->scene(scene);
#endif
  const auto paint = uiPaint();
  const auto target = glyphTarget();
  return xp_ui_render(&scene, &target, &paint, resources) != 0;
}

bool GfxRenderer::drawUiScene(const XpUiScene& scene, const XpGlyphTarget& target, const XpUiPaint* resources) const {
#if (FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3) || defined(XP_HOME_BAND_TEST)
  if (recordingPlan()) {
    xp_ui_plan_refuse(&recorder_->plan);
    return false;
  }
#endif
#if FREEINK_BAND_ONLY
  if (target.rows >= panelHeight) return false;
#endif
  // Font and legacy resource services use the same borrowed band as geometry.
  if (target.width != panelWidth || target.height != panelHeight || target.stride != panelWidthBytes ||
      target.orientation != static_cast<uint8_t>(orientation) || target.plane != static_cast<uint8_t>(renderMode) ||
      !target.buffer || target.rows <= 0 || target.originY < 0 || target.originY > panelHeight - target.rows ||
      target.bufferLen < static_cast<uint32_t>(panelWidthBytes * target.rows))
    return false;
  const auto previousTarget = glyphTarget();
  if (target.absolute != previousTarget.absolute || target.scanning != previousTarget.scanning) return false;
  const bool previousStrip = _stripActive;
  const auto previousClip = getClipRect();
  const bool rebound = target.buffer != previousTarget.buffer || target.originY != previousTarget.originY ||
                       target.rows != previousTarget.rows;
  if (rebound) beginStripTarget(target.buffer, target.originY, target.rows);
  setClipRect(target.clip.left, target.clip.top, std::max<int32_t>(0, target.clip.right - target.clip.left),
              std::max<int32_t>(0, target.clip.bottom - target.clip.top));
  const bool result = drawUiScene(scene, resources);
  if (rebound) {
    if (previousStrip)
      beginStripTarget(previousTarget.buffer, previousTarget.originY, previousTarget.rows);
    else
      endStripTarget();
  }
  setClipRect(previousClip[0], previousClip[1], previousClip[2], previousClip[3]);
  return result;
}

#if defined(XP_FBF_COMPARE) && XP_FBF_COMPARE
#include <Logging.h>
#include <Memory.h>

bool GfxRenderer::compareUiBands(const XpUiScene& scene, const XpUiPaint* resources, PreparedScreenText& text) const {
  auto target = glyphTarget();
  const uint8_t* reference = target.buffer;
  auto scratch = makeUniqueNoThrow<uint8_t[]>(comparisonBandRows * target.stride);
  if (!scratch || !reference || target.strip || target.plane != BW) return false;
  target.buffer = scratch.get();
  target.strip = 1;
  target.originY = 0;
  target.rows = std::min<int32_t>(comparisonBandRows, target.height);
  target.bufferLen = target.rows * target.stride;
  text.beginPreparation();
  if (!drawUiScene(scene, target, resources) || !text.finishPass()) return false;
  unsigned compared = 0;
  for (int y = 0; y < target.height; y += comparisonBandRows) {
    target.originY = y;
    target.rows = std::min<int32_t>(comparisonBandRows, target.height - y);
    target.bufferLen = target.rows * target.stride;
    memset(target.buffer, 0xa5, target.bufferLen);
    if (!text.beginBand() || !drawUiScene(scene, target, resources) || !text.finishPass() ||
        memcmp(target.buffer, reference + y * target.stride, target.bufferLen) != 0)
      return false;
    ++compared;
  }
  LOG_INF("FBF", "Compared bands=%u rows=%d last=%d", compared, target.height, target.rows);
  return true;
}
#endif
