#pragma once

#include <SdCardFontRegistry.h>

#ifdef XP_SD_FONT_CATALOG
using ReaderFontCatalog = SdFontCatalog;
#else
using ReaderFontCatalog = SdCardFontRegistry;
#endif

#include <cstddef>
#include <cstdint>
#include <cstring>
#include <vector>

#include "../lib/EpdFont/BuiltinReaderFonts.h"

// Reader font size is stored as an actual point size (see CrossPointSettings::
// fontPointSize), not an abstract Small/Medium/Large slot. The selectable sizes
// therefore come from whichever family is active: the built-in or vector set
// below, or the .cpfont files a user installed for an SD family.

// Vector (.ttf/.otf) fonts offer every whole point size from 8 through 22.
inline constexpr uint8_t VECTOR_READER_POINT_SIZES[] = {8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20, 21, 22};

// Native EPUB resources consume a vector. The Rust catalog supplies its reserve
// policy and one bit per selectable size, including the built-in fallback.
inline std::vector<uint8_t> readerFontPointSizes(const XpSdChoices& choices) {
  std::vector<uint8_t> result;
  if (choices.reserve) result.reserve(choices.reserve);
  for (unsigned n = 0; n < 256; ++n)
    if (choices.sizes[n / 32] & (1u << (n % 32))) result.push_back(n);
  return result;
}

inline std::vector<uint8_t> readerFontPointSizes(const ReaderFontCatalog* registry, const char* name) {
  XpSdCatalogView view{};
  const XpSdCatalogQuery query{XP_SD_SELECTABLE_SIZES, 0, 0, reinterpret_cast<const uint8_t*>(name),
                               name ? std::strlen(name) : 0};
  XpSdChoices choices{};
  choices.reserve = xp_sd_catalog_query(registry ? registry->raw() : nullptr, &query, &view);
  std::memcpy(choices.sizes, view.sizes, sizeof(choices.sizes));
  return readerFontPointSizes(choices);
}

// Closest entry in `sizes` (ascending, `count` > 0) to `pt`; ties resolve to the
// smaller size. Takes a raw range rather than a vector because getReaderFontId()
// runs inside the page render loop and must not allocate.
inline uint8_t snapToNearestPointSize(const uint8_t* sizes, const size_t count, const uint8_t pt) {
  if (!sizes || count == 0) return pt;

  uint8_t best = sizes[0];
  uint8_t bestDelta = best > pt ? best - pt : pt - best;
  for (size_t i = 1; i < count; i++) {
    const uint8_t delta = sizes[i] > pt ? sizes[i] - pt : pt - sizes[i];
    // Strictly-less keeps the smaller size on a tie, since `sizes` is ascending.
    if (delta < bestDelta) {
      best = sizes[i];
      bestDelta = delta;
    }
  }
  return best;
}

inline uint8_t snapToNearestPointSize(const std::vector<uint8_t>& sizes, const uint8_t pt) {
  return sizes.empty() ? pt : snapToNearestPointSize(sizes.data(), sizes.size(), pt);
}
