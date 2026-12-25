#pragma once

#include <algorithm>
#include <cstdint>
#include <cstring>
#include <map>
#include <string>
#include <vector>

// A card in memory. `failReadsAfter` makes a read past that file offset fail.
namespace card {
inline std::map<std::string, std::vector<uint8_t>> files;
inline int opens = 0;
inline int open = 0;
inline size_t failReadsAfter = SIZE_MAX;
}  // namespace card

class HalFile {
 public:
  HalFile() = default;
  ~HalFile() { close(); }
  HalFile(const HalFile&) = delete;
  HalFile& operator=(const HalFile&) = delete;
  size_t size() const { return bytes_->size(); }
  bool seek(const size_t at) {
    at_ = at;
    return bytes_ != nullptr && at <= bytes_->size();
  }
  int read(void* out, const size_t count) {
    const size_t n = std::min(count, bytes_->size() - at_);
    if (at_ + n > card::failReadsAfter) return -1;
    std::memcpy(out, bytes_->data() + at_, n);
    at_ += n;
    return static_cast<int>(n);
  }
  void close() {
    if (bytes_ != nullptr) card::open--;
    bytes_ = nullptr;
  }

 private:
  friend class HalStorage;
  const std::vector<uint8_t>* bytes_ = nullptr;
  size_t at_ = 0;
};

class HalStorage {
 public:
  bool openFontFile(const char* path, HalFile& file) {
    card::opens++;
    const auto found = card::files.find(path);
    if (found == card::files.end()) return false;
    file.close();
    file.bytes_ = &found->second;
    file.at_ = 0;
    card::open++;
    return true;
  }
};

inline HalStorage Storage;
