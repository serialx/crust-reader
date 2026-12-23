#pragma once

#include <Print.h>
#include <common/FsApiConstants.h>  // for oflag_t
#include <freertos/semphr.h>

#include <memory>
#include <string>
#include <vector>

class HalFile;

enum class UsbDriveState : uint8_t {
  Unsupported,
  WaitingForHost,
  Connected,
  Ejected,
  Disconnected,
  IoError,
};

class HalStorage {
 public:
  HalStorage();
  bool begin();
  // Flush the volume after all users stop. SDMMC also releases the host and pads
  // on success. A failed flush is logged and sleep still proceeds.
  void prepareForDeepSleep();
  // USB Drive exclusively owns the SD card while active. Callers must stop
  // all filesystem work before beginUsbDrive(), then reboot after endUsbDrive().
  bool beginUsbDrive();
  bool disconnectUsbDriveHost();
  void endUsbDrive();
  UsbDriveState usbDriveState() const;
  bool usbDriveHostSuspended() const;
  // Card capacity and used space (the first used-space call scans the FAT; the SDK caches it ~20 s).
  uint64_t sdTotalBytes();
  // False means unavailable, including a failed scan; zero can also be a valid result.
  bool sdUsedBytes(uint64_t& usedBytes);
  // Read the entire file at `path` into a String. Returns empty string on failure.
  String readFile(const char* path);
  // Low-memory helpers:
  // Stream the file contents to a `Print` (e.g. `Serial`, or any `Print`-derived object).
  // Returns true on success, false on failure.
  bool readFileToStream(const char* path, Print& out, size_t chunkSize = 256);
  // Read the whole file at `path` into `out`. Fails (without allocating) on
  // missing, directory, empty, above-`cap`, or short-read files.
  bool readFileToString(const char* moduleName, const std::string& path, size_t cap, std::string& out);
  // Native leaf for Rust callers. Same cap and heap reserve as readFileToString.
  bool readBoundedFile(const char* moduleName, const std::string& path, size_t cap, std::string& out);
  // Replacements reserve the .tmp and .bak siblings for staging and rollback.
  // Returns true on success.
  bool writeFile(const char* path, const String& content);
  // SDK text transaction over borrowed encoded bytes; retains StorageLock throughout.
  bool writeFileAtomic(const char* path, const uint8_t* bytes, size_t size);
  // Ensure a directory exists, creating it if necessary. Returns true on success.
  bool ensureDirectoryExists(const char* path);

  HalFile open(const char* path, const oflag_t oflag = O_RDONLY);
  HalFile createExclusive(const char* path);
  bool mkdir(const char* path, const bool pFlag = true);
  bool exists(const char* path);
  bool isDirectory(const char* path);
  bool remove(const char* path);
  bool rename(const char* oldPath, const char* newPath);
  // Publish a closed temporary using the reserved .bak sibling of the destination.
  bool replaceFile(const char* tmpPath, const char* path);
  bool rmdir(const char* path);

  // Read/write opens return false and leave a default handle if the handle allocation fails.
  bool openFileForRead(const char* moduleName, const char* path, HalFile& file);
  bool openFileForRead(const char* moduleName, const std::string& path, HalFile& file);
  // The same open for a card font and for a picture on a book page. A paint can call
  // them deep on its stack, so the line for a failed open goes to the log queue.
  bool openFontFile(const char* path, HalFile& file);
  bool openPageJpeg(const char* path, HalFile& file);
  bool openPagePicture(const char* moduleName, const char* path, HalFile& file);
  bool openFileForWrite(const char* moduleName, const char* path, HalFile& file);
  bool openFileForWrite(const char* moduleName, const std::string& path, HalFile& file);
  bool openFileForWrite(const char* moduleName, const String& path, HalFile& file);
  bool removeDir(const char* path);

  static HalStorage& getInstance() { return instance; }

  class StorageLock;  // private class, used internally

 private:
  bool openForPaint(const char* moduleName, const char* path, HalFile& file);

  static HalStorage instance;

  SemaphoreHandle_t storageMutex = nullptr;
};

#define Storage HalStorage::getInstance()

class HalFile : public Print {
  friend class HalStorage;
  class Impl;
  std::unique_ptr<Impl> impl;
  explicit HalFile(std::unique_ptr<Impl> impl);

 public:
  HalFile();
  ~HalFile();
  HalFile(HalFile&&);
  HalFile& operator=(HalFile&&);
  HalFile(const HalFile&) = delete;
  HalFile& operator=(const HalFile&) = delete;

  void flush();
  size_t getName(char* name, size_t len);
  size_t size();
  size_t fileSize();
  uint64_t fileSize64();
#if CONFIG_IDF_TARGET_ESP32C3
  uint32_t sourceIdentity();
#endif
  uint32_t modificationTime();
  bool seek(size_t pos);
  bool seek64(uint64_t pos);
  bool seekCur(int64_t offset);
  bool seekSet(size_t offset);
  bool truncate(uint64_t length);
  int available() const;
  size_t position() const;
  bool hasReadError() const;
  int read(void* buf, size_t count);
  int read();  // read a single byte
  size_t write(const uint8_t* buf, size_t count) override;
  size_t write(const void* buf, size_t count);
  size_t write(uint8_t b) override;
  bool rename(const char* newPath);
  bool isDirectory() const;
  void rewindDirectory();
  bool close();
  HalFile openNextFile();
  bool isOpen() const;
  operator bool() const;
};

// Downstream code must use Storage instead of SdMan
#ifdef SdMan
#undef SdMan
#endif
