#pragma once
#include "TextSettingsPreview.h"
#include "components/ListBandPresentation.h"
class MappedInputManager;
namespace textsettings {
void storage(GfxRenderer&, MappedInputManager&, uint8_t operation, void* storage, void* data);
struct Buffered {
  const XpUiCommand* command;
  XpUiRect clip;
  const char* label;
  int16_t padding, gap;
};
}  // namespace textsettings
#if FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3

namespace textsettings {
PreviewLayout& previewLayout(void* raw);
struct Delivery {
  PresentationSource::Use visit;
  void* context;
  DetachedRows* rows;
};
struct Frame {
  XpUiTextPreviewOps ops;
  void* storage;
  PresentationSource source;
  const Delivery* delivery;
  const char* caption;
  const char* (*label)(void*, uint32_t);
  void (*publish)(void*, int32_t, uint16_t);
  int32_t font;
  int16_t padding, gap;
};
static_assert(sizeof(Frame) == 9 * sizeof(void*) + 8 && sizeof(Delivery) == 3 * sizeof(void*));
bool present(const Frame&, const XpUiScene&, const XpUiPaint&);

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
  const Delivery* delivery;
  std::unique_ptr<ListBandPresentation> frame{};
  bool prepare(const XpUiScene&, const XpUiPaint&, const XpUiTextPreviewOps&);
};
}  // namespace textsettings
#endif
