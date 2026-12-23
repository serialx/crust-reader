#pragma once

#include <cstdint>
#include <cstdio>
#include <filesystem>
#include <string>
#include <utility>

#include "../../hal_fake_strict.h"

namespace HalFileTest {
inline size_t failSeekAt = SIZE_MAX;
inline size_t failReadAt = SIZE_MAX;
inline bool failNextWrite = false;
inline bool failNextClose = false;
}  // namespace HalFileTest

constexpr int O_WRITE = 1;
constexpr int O_CREAT = 2;
constexpr int O_TRUNC = 4;

class HalFile {
 public:
  HalFile() = default;
  explicit HalFile(const char* path) { open(path, "wb"); }
  ~HalFile() {
    if (hasImpl_) close();
  }
  HalFile(HalFile&& other) noexcept { *this = std::move(other); }
  HalFile(const HalFile&) = delete;
  HalFile& operator=(const HalFile&) = delete;
  HalFile& operator=(HalFile&& other) noexcept {
    if (file_) close();
    file_ = std::exchange(other.file_, nullptr);
    writeBytesLeft_ = other.writeBytesLeft_;
    hasImpl_ = std::move(other.hasImpl_);
    return *this;
  }

  bool open(const char* path, const char* mode) {
    hasImpl_ = true;  // HalStorage installs an impl even when the open fails.
    close();
    file_ = std::fopen(path, mode);
    return file_ != nullptr;
  }
  int available() const {
    hal_fake::requireImpl(hasImpl_, "available", "");
    return file_ ? static_cast<int>(size() - position()) : 0;
  }
  size_t read(void* buffer, size_t count) {
    hal_fake::requireImpl(hasImpl_, "read", "");
    return position() == HalFileTest::failReadAt ? 0 : (file_ ? std::fread(buffer, 1, count, file_) : 0);
  }
  size_t write(const void* buffer, size_t count) {
    hal_fake::requireImpl(hasImpl_, "write", "");
    if (HalFileTest::failNextWrite) {
      HalFileTest::failNextWrite = false;
      return 0;
    }
    const size_t allowed = count < writeBytesLeft_ ? count : writeBytesLeft_;
    const size_t written = file_ ? std::fwrite(buffer, 1, allowed, file_) : 0;
    writeBytesLeft_ -= written;
    return written;
  }
  size_t write(uint8_t byte) { return write(&byte, 1); }
  bool flush() {
    hal_fake::requireImpl(hasImpl_, "flush", "");
    return file_ && std::fflush(file_) == 0;
  }
  bool seek(size_t pos) {
    hal_fake::requireImpl(hasImpl_, "seek", "");
    return pos != HalFileTest::failSeekAt && file_ && std::fseek(file_, static_cast<long>(pos), SEEK_SET) == 0;
  }
  bool seekCur(size_t offset) {
    hal_fake::requireImpl(hasImpl_, "seekCur", "");
    return file_ && std::fseek(file_, static_cast<long>(offset), SEEK_CUR) == 0;
  }
  bool close() {
    hal_fake::requireImpl(hasImpl_, "close", "");
    if (!file_) return false;
    const bool ok = std::fclose(file_) == 0;
    file_ = nullptr;
    if (HalFileTest::failNextClose) {
      HalFileTest::failNextClose = false;
      return false;
    }
    return ok;
  }
  bool isOpen() const { return file_ != nullptr; }
  explicit operator bool() const { return isOpen(); }
  size_t position() const {
    hal_fake::requireImpl(hasImpl_, "position", "");
    return file_ ? static_cast<size_t>(std::ftell(file_)) : 0;
  }
  size_t size() const {
    hal_fake::requireImpl(hasImpl_, "size", "");
    if (!file_) return 0;
    const long offset = std::ftell(file_);
    std::fseek(file_, 0, SEEK_END);
    const long end = std::ftell(file_);
    std::fseek(file_, offset, SEEK_SET);
    return end > 0 ? static_cast<size_t>(end) : 0;
  }

  size_t write(const uint8_t* buffer, size_t count) { return write(static_cast<const void*>(buffer), count); }
  void limitWritesTo(size_t count) { writeBytesLeft_ = count; }

 private:
  std::FILE* file_ = nullptr;
  size_t writeBytesLeft_ = SIZE_MAX;
  hal_fake::Impl hasImpl_;  // Stands in for HalFile::impl: a move leaves the source without one.
};

class HalStorage {
 public:
  static HalStorage& getInstance() {
    static HalStorage instance;
    return instance;
  }
  int readOpens = 0;
  std::string dictionaryTempPath;
  std::string resolvePath(const std::string& path) const {
    return path == "/.crosspoint/dicthtml.tmp" && !dictionaryTempPath.empty() ? dictionaryTempPath : path;
  }
  HalFile open(const char* path, int) { return HalFile(resolvePath(path).c_str()); }
  bool openFileForRead(const char*, const std::string& path, HalFile& file) {
    readOpens++;
    return file.open(resolvePath(path).c_str(), "rb");
  }
  bool openPagePicture(const char* module, const char* path, HalFile& file) {
    return openFileForRead(module, path, file);
  }
  bool openFileForWrite(const char*, const std::string& path, HalFile& file) { return file.open(path.c_str(), "wb"); }
  bool exists(const char* path) const {
    std::FILE* file = std::fopen(path, "rb");
    if (!file) return false;
    std::fclose(file);
    return true;
  }
  bool remove(const std::string& path) { return std::remove(resolvePath(path).c_str()) == 0; }
  bool rename(const char* from, const char* to) { return std::rename(from, to) == 0; }
  bool mkdir(const char* path) {
    return std::filesystem::create_directories(path) || std::filesystem::is_directory(path);
  }
};

#define Storage HalStorage::getInstance()

inline uint32_t millis() { return 0; }
inline void delay(uint32_t) {}
