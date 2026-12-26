#pragma once

#include <xp_epub_session.h>

// Native layout operands used with the pinned SMALL_FONT_ID alphabet.
struct DefinitionBandHeader {
  XpUiRect band;
  int16_t inset, strip, glyphWidth, glyphHeight, gap;
  uint8_t left, centered, percentage;
  bool clock, twelveHour;
  int32_t font;
};
struct DefinitionBand;
class PreparedScreenText;
extern "C" {
PreparedScreenText* xp_native_dictionary_labels_prepare();
bool xp_native_dictionary_labels_next(PreparedScreenText*);
bool xp_native_dictionary_labels_finish(PreparedScreenText*);
DefinitionBand* xp_native_definition_band_begin(const XpDefinitionPayloadStorage*, int32_t page, XpAppText*);
uint8_t* xp_native_definition_band_arena(DefinitionBand*, size_t);
bool xp_native_definition_band_prepare(DefinitionBand*, const XpDefinitionPayloadStorage*, XpUiRect header,
                                       int32_t page, int32_t pages, DefinitionBandHeader*);
void xp_native_definition_band_drop(DefinitionBand*);
void xp_native_definition_band_title(const DefinitionBand*);
void xp_native_definition_band_battery(const DefinitionBand*, int16_t x, uint16_t percentage, bool charging);
}
