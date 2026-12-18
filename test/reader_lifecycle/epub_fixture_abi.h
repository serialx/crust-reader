#pragma once
#include <cstddef>

// Historical fixture indices include the catalog-off font_sizes slot at 24.
#ifdef XP_SD_FONT_CATALOG
constexpr std::size_t xpTestEpubLeafCount = 155;
constexpr std::size_t xpTestEpubLeafSlot(std::size_t legacy) {
  return legacy - (legacy >= 24) - (legacy > 75) - (legacy > 145);
}
#else
constexpr std::size_t xpTestEpubLeafCount = 156;
constexpr std::size_t xpTestEpubLeafSlot(std::size_t legacy) { return legacy - (legacy > 75) - (legacy > 145); }
#endif
