#pragma once

#include <HalStorage.h>
#include <Memory.h>  // UpdateStorage uses makeUniqueNoThrow for the catalog.
#include <xp_json.h>

// UpdateStorage owns the open file. Rust owns the read window and all spans.
class FontManifestReader {
 public:
  explicit FontManifestReader(HalFile& file) : input_{&file, readFile, file.size()} {}
  const XpJsonInput& source() const { return input_; }

 private:
  static bool readFile(void* ctx, size_t offset, uint8_t* dest, size_t len) {
    auto& file = *static_cast<HalFile*>(ctx);
    return (file.position() == offset || file.seek(offset)) && file.read(dest, len) == static_cast<int>(len);
  }
  XpJsonInput input_;
};
