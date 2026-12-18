#pragma once
#include "components/ListBandPresentation.h"
#if FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3
#include "TextSettingsPreview.h"

namespace textsettings {
// The render task keeps the frame installed until Rust returns from refresh.
// Replay transfers it to the row consumer instead.
struct Bands {
  GfxRenderer& renderer;
  MappedInputManager& input;
  ListBandPresentation::Receipt& receipt;
  PreviewLayout& layout;
  const char* caption;
  const char* (*label)(void*, uint32_t);
  int fontId;
  int16_t padding, gap;
  bool replay = false;
  PresentationSource::Use use = nullptr;
  void* context = nullptr;
  DetachedRows* rows = nullptr;
  std::unique_ptr<ListBandPresentation> frame{};
  bool prepare(const XpUiScene&, const XpUiPaint&, const XpUiTextPreviewOps&);
};
}  // namespace textsettings
#endif
