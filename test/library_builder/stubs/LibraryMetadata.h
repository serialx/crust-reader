#pragma once

#include <map>
#include <string>

#include "HalStorage.h"

struct FakeMetadata {
  std::string title = "Title";
  std::string author = "Author";
  bool success = true;
};

inline std::map<std::string, FakeMetadata> bookMetadata;

namespace fake {
inline bool metadata(const uint8_t* path, const uint8_t** title, size_t* titleLen, const uint8_t** author,
                     size_t* authorLen) {
  ++parses;
  const auto& record = bookMetadata[reinterpret_cast<const char*>(path)];
  if (!record.success) return false;
  *title = reinterpret_cast<const uint8_t*>(record.title.data());
  *titleLen = record.title.size();
  *author = reinterpret_cast<const uint8_t*>(record.author.data());
  *authorLen = record.author.size();
  return true;
}
}  // namespace fake
