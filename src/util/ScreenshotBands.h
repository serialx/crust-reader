#pragma once
#include <GfxRenderer.h>
#include <HalStorage.h>
#include <xp_app.h>

#include <memory>

#if FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3
#include <PresentationSource.h>
#endif

namespace screenshot {
// The box that confirms a saved screenshot, inside the visible part of the screen.
XpUiRect border(const GfxRenderer& renderer);

struct Source {
  GfxRenderer& renderer;
  const char* filename;
#if FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3
  const PresentationSource* presentation = nullptr;
  PresentationRows* rows = nullptr;
#endif
};

struct File {
  HalFile handle;
#if FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3
  PresentationRows* rows = nullptr;
  GfxRenderer::Orientation orientation{};
  std::unique_ptr<uint8_t[]> strip, rotated;
  int16_t chunkRows = 0;
  mutable int16_t stripFirst = -1;  // The band that strip holds for a landscape file.
  bool prepare(const Source& source);
#endif
};
}  // namespace screenshot
