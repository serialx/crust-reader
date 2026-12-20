#pragma once

#include <HalStorage.h>
#include <Memory.h>
#include <xp_json.h>

#include <algorithm>
#include <cstring>
#include <memory>

// Views refer to the downloaded manifest and remain valid until its file is closed.
class FontManifestReader {
 public:
  explicit FontManifestReader(HalFile& file)
      : file_(file), input_{this, read, file.size()}, cache_(makeUniqueNoThrow<uint8_t[]>(WINDOW)) {}
  const XpJsonInput& source() const { return input_; }

 private:
  // Nearby field queries revisit the same bytes. Keep one SD sector's worth
  // of input, independent of catalog size. Rust owns JSON parsing and spans.
  static constexpr size_t WINDOW = 512;
  static bool read(void* ctx, size_t offset, uint8_t* dest, size_t len) {
    auto& self = *static_cast<FontManifestReader*>(ctx);
    if (offset > self.input_.size || len > self.input_.size - offset) return false;
    if (!self.cache_ || len > WINDOW) return self.readFile(offset, dest, len);
    if (offset < self.start_ || offset + len > self.end_) {
      const size_t count = std::min(WINDOW, self.input_.size - offset);
      self.end_ = 0;
      if (!self.readFile(offset, self.cache_.get(), count)) return false;
      self.start_ = offset;
      self.end_ = offset + count;
    }
    std::memcpy(dest, self.cache_.get() + (offset - self.start_), len);
    return true;
  }
  bool readFile(size_t offset, uint8_t* dest, size_t len) {
    return (file_.position() == offset || file_.seek(offset)) && file_.read(dest, len) == static_cast<int>(len);
  }
  HalFile& file_;
  size_t start_ = 0;
  size_t end_ = 0;
  XpJsonInput input_;
  std::unique_ptr<uint8_t[]> cache_;
};
