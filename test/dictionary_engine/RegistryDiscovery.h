#pragma once
// Preserve the legacy host discovery transcript, including its host-library
// ordering. The board permutation is checked separately by DictionaryNativeFreeze.
#include <algorithm>

#include "StringUtils.h"
namespace DictionaryRegistry {
inline void sortByName(std::vector<DictionaryEntry>& out);
inline void discover(std::vector<DictionaryEntry>& out) {
  out.clear();
  out.reserve(8);
  Context context;
  context.output = &out;
  const auto io = services(context);
  xp_dictionary_registry(&io, nullptr, 0, true);
  sortByName(out);
}

inline void sortByName(std::vector<DictionaryEntry>& out) {
  std::sort(out.begin(), out.end(), [](const DictionaryEntry& a, const DictionaryEntry& b) {
    return StringUtils::asciiCaseCmp(a.name.c_str(), b.name.c_str()) < 0;
  });
}
}  // namespace DictionaryRegistry
