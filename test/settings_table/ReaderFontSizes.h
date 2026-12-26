// Frozen declarations for the 6d07ff598 settings oracle. Only the built-in header path changed.
#pragma once

#include <SdCardFontRegistry.h>

#ifdef XP_SD_FONT_CATALOG
using ReaderFontCatalog = SdFontCatalog;
#else
using ReaderFontCatalog = SdCardFontRegistry;
#endif

#include <cstddef>
#include <cstdint>
#include <vector>

#include "BuiltinReaderFonts.h"

// Reader font size is stored as an actual point size (see CrossPointSettings::
// fontPointSize), not an abstract Small/Medium/Large slot. The selectable sizes
// therefore come from whichever family is active: the built-in or vector set
// below, or the .cpfont files a user installed for an SD family.

// Vector (.ttf/.otf) fonts offer every whole point size from 8 through 22.
inline constexpr uint8_t VECTOR_READER_POINT_SIZES[] = {8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20, 21, 22};

// Point sizes selectable for the active reader font, ascending: the vector set
// or installed .cpfont sizes for a known SD family, otherwise the built-in set.
// Never returns empty.
std::vector<uint8_t> readerFontPointSizes(const ReaderFontCatalog* registry, const char* sdFamilyName);

#ifdef XP_SD_FONT_CATALOG
// Copy policy results without selecting a family or fallback.
std::vector<uint8_t> readerFontPointSizes(const XpSdChoices& choices);
#endif

// Closest entry in `sizes` (ascending, `count` > 0) to `pt`; ties resolve to the
// smaller size. Takes a raw range rather than a vector because getReaderFontId()
// runs inside the page render loop and must not allocate.
uint8_t snapToNearestPointSize(const uint8_t* sizes, size_t count, uint8_t pt);

inline uint8_t snapToNearestPointSize(const std::vector<uint8_t>& sizes, const uint8_t pt) {
  return sizes.empty() ? pt : snapToNearestPointSize(sizes.data(), sizes.size(), pt);
}
