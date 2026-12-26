#pragma once
#include <cstdint>
class SdCardFontSystem;
class CrossPointSettings {
 public:
  char sdFontFamilyName[64]{};
  char uiFontFamilyName[128]{};
  uint8_t fontPointSize = 14;
  const SdCardFontSystem* readerFonts = nullptr;
  // The frozen SD and vector systems still bind the original callback.
  int (*sdFontIdResolver)(void*, const char*, uint8_t) = nullptr;
  void* sdFontResolverCtx = nullptr;
  int getReaderFontId() const;
  int getReaderFontId(uint8_t pointSize) const;
  bool saveToFile() const;
  void clearSdFontFamily();
};
extern CrossPointSettings systemSettings;
#define SETTINGS systemSettings
