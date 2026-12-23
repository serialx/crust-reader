#include "HalStorage.h"

#include <FS.h>  // need to be included before SdFat.h for compatibility with FS.h's File class
#include <Logging.h>
#include <Memory.h>
#include <SDCardManager.h>
#include <esp_heap_caps.h>
#if CONFIG_IDF_TARGET_ESP32C3
#include <esp_rom_crc.h>
#endif
#include <xp_hal.h>
#if FREEINK_CAP_USB_MSC
#include <UsbMassStorage.h>
#endif

#include <cassert>

#define SDCard SDCardManager::getInstance()

namespace {
#if FREEINK_CAP_USB_MSC
freeink::UsbMassStorage usbMassStorage;
#endif
}  // namespace

HalStorage HalStorage::instance;

HalStorage::HalStorage() {
  // Recursive so the same task can re-enter StorageLock without self-deadlock.
  // openFileForRead/Write take the lock and then assign to a HalFile&
  // out-param; if that out-param already held an Impl, its destructor takes
  // the lock again to close the prior FsFile under serialization (see
  // HalFile::Impl::~Impl below). Priority inheritance still applies to
  // recursive mutexes.
  storageMutex = xSemaphoreCreateRecursiveMutex();
  assert(storageMutex != nullptr);
}

// Setup calls begin() before any storage users start.
bool HalStorage::begin() { return SDCard.begin(); }

// For the rest of the methods, we acquire the mutex to ensure thread safety

class HalStorage::StorageLock {
 public:
  StorageLock() { xSemaphoreTakeRecursive(HalStorage::getInstance().storageMutex, portMAX_DELAY); }
  ~StorageLock() { xSemaphoreGiveRecursive(HalStorage::getInstance().storageMutex); }
};

void HalStorage::prepareForDeepSleep() {
  StorageLock lock;
  // Sleep still proceeds if the card sync fails.
  if (!SDCard.shutdown()) LOG_ERR("SD", "Shutdown failed, continuing to sleep");
}

bool HalStorage::beginUsbDrive() {
#if FREEINK_CAP_USB_MSC
  StorageLock lock;
  const XpHalUsbServices services{
      nullptr, [](void*) { return reinterpret_cast<XpHalBlockDevice*>(SDCard.detachFilesystemForRawAccess()); },
      [](void*, XpHalBlockDevice* device) {
        return usbMassStorage.begin(reinterpret_cast<decltype(SDCard.detachFilesystemForRawAccess())>(device));
      },
      [](void*) { return SDCard.begin(); },
      [](void*, uint32_t event, uint32_t, uint32_t, uint32_t, uint32_t) {
        switch (event) {
          case 0:
            LOG_ERR("USB", "USB Drive requires a mounted SD filesystem");
            break;
          case 1:
            LOG_ERR("USB", "USB Drive MSC initialization failed");
            break;
          case 2:
            LOG_ERR("USB", "Unable to remount SD card after USB Drive startup failure");
            break;
        }
      }};
  return xp_hal_usb_begin(&services);
#else
  return false;
#endif
}

bool HalStorage::disconnectUsbDriveHost() {
#if FREEINK_CAP_USB_MSC
  StorageLock lock;
  return usbMassStorage.disconnectHost();
#else
  return false;
#endif
}

bool HalStorage::usbDriveHostSuspended() const {
#if FREEINK_CAP_USB_MSC
  StorageLock lock;
  return usbMassStorage.hostSuspended();
#else
  return false;
#endif
}

void HalStorage::endUsbDrive() {
#if FREEINK_CAP_USB_MSC
  StorageLock lock;
  // The USB owner still restarts if the flush fails.
  if (!usbMassStorage.end()) LOG_ERR("USB", "Drive flush failed, continuing teardown");
#endif
}

UsbDriveState HalStorage::usbDriveState() const {
#if FREEINK_CAP_USB_MSC
  StorageLock lock;
  switch (usbMassStorage.state()) {
    case freeink::UsbMassStorageState::WaitingForHost:
      return UsbDriveState::WaitingForHost;
    case freeink::UsbMassStorageState::Connected:
    case freeink::UsbMassStorageState::Accessed:
      return UsbDriveState::Connected;
    case freeink::UsbMassStorageState::Ejected:
      return UsbDriveState::Ejected;
    case freeink::UsbMassStorageState::Disconnected:
      return UsbDriveState::Disconnected;
    case freeink::UsbMassStorageState::IoError:
      return UsbDriveState::IoError;
    case freeink::UsbMassStorageState::Idle:
      break;
  }
#endif
  return UsbDriveState::Unsupported;
}

#define HAL_STORAGE_WRAPPED_CALL(method, ...) \
  HalStorage::StorageLock lock;               \
  return SDCard.method(__VA_ARGS__);

uint64_t HalStorage::sdTotalBytes() { HAL_STORAGE_WRAPPED_CALL(sdTotalBytes); }
bool HalStorage::sdUsedBytes(uint64_t& usedBytes) { HAL_STORAGE_WRAPPED_CALL(sdUsedBytes, usedBytes); }

String HalStorage::readFile(const char* path) { HAL_STORAGE_WRAPPED_CALL(readFile, path); }

bool HalStorage::readFileToStream(const char* path, Print& out, size_t chunkSize) {
  HAL_STORAGE_WRAPPED_CALL(readFileToStream, path, out, chunkSize);
}

// Composed of already-locked HalStorage/HalFile operations; needs no
// StorageLock of its own.
bool HalStorage::readFileToString(const char* moduleName, const std::string& path, size_t cap, std::string& out) {
  out.clear();
  struct Context {
    const char* module;
    const std::string& path;
    std::string& out;
    HalFile file;
    size_t size = 0;
  } ctx{moduleName, path, out, {}, 0};
  const XpHalReadServices services{&ctx,
                                   [](void* raw) {
                                     auto& c = *static_cast<Context*>(raw);
                                     return Storage.openFileForRead(c.module, c.path, c.file);
                                   },
                                   [](void* raw) { return static_cast<Context*>(raw)->file.isDirectory(); },
                                   [](void* raw) {
                                     auto& c = *static_cast<Context*>(raw);
                                     c.size = c.file.fileSize();
                                     return c.size;
                                   },
                                   [](void*) { return heap_caps_get_largest_free_block(MALLOC_CAP_8BIT); },
                                   [](void* raw, size_t size) -> int32_t {
                                     auto& c = *static_cast<Context*>(raw);
                                     c.out.resize(size);
                                     return c.file.read(c.out.data(), size);
                                   }};
  const auto result = xp_hal_read_string(&services, cap);
  if (result == 2) {
    LOG_ERR(moduleName, "readFileToString OOM: %u bytes for %s", static_cast<unsigned>(ctx.size), path.c_str());
  }
  return result == 1;
}

bool HalStorage::readBoundedFile(const char* moduleName, const std::string& path, size_t cap, std::string& out) {
  out.clear();
  HalFile file;
  if (!openFileForRead(moduleName, path, file) || file.isDirectory()) return false;
  const size_t size = file.fileSize();
  if (size == 0 || size > cap) return false;
  if (heap_caps_get_largest_free_block(MALLOC_CAP_8BIT) < size + 512) {
    LOG_ERR(moduleName, "readFileToString OOM: %u bytes for %s", static_cast<unsigned>(size), path.c_str());
    return false;
  }
  out.resize(size);
  return file.read(out.data(), size) == static_cast<int32_t>(size);
}

bool HalStorage::writeFile(const char* path, const String& content) {
  HAL_STORAGE_WRAPPED_CALL(writeFile, path, content);
}

bool HalStorage::writeFileAtomic(const char* path, const uint8_t* bytes, const size_t size) {
  StorageLock lock;
  // Match writeFile without copying the encoded bookmarks into another String.
  if (!SDCard.recoverWrittenFile(path)) return false;
  const String tmp = String(path) + ".tmp";
  if (tmp.length() != strlen(path) + 4) return false;
  FsFile f;
  if (!SDCard.openFileForWrite("SD", tmp.c_str(), f)) {
    if (logSerial) logSerial.printf("Failed to open file for write: %s\n", tmp.c_str());
    return false;
  }
  const bool complete = f.write(bytes, size) == size;
  const bool synced = complete && f.sync();
  const bool closed = f.close();
  if (!synced || !closed) {
    if (logSerial) logSerial.printf("Could not finish write, keeping previous %s\n", path);
    SDCard.remove(tmp.c_str());
    return false;
  }
  if (!SDCard.replaceFile(tmp.c_str(), path)) {
    SDCard.remove(tmp.c_str());
    return false;
  }
  return true;
}

bool HalStorage::ensureDirectoryExists(const char* path) { HAL_STORAGE_WRAPPED_CALL(ensureDirectoryExists, path); }

class HalFile::Impl {
 public:
  Impl() = default;
  Impl(FsFile&& fsFile) : file(std::move(fsFile)) {}
  // SdFat is not thread-safe; FsFile::close() touches SD/SPI and must run
  // under StorageLock or it races SdSpiCard::m_spiActive across tasks and
  // trips FreeRTOS's xTaskPriorityDisinherit assert. The FsFile member
  // destructor (DESTRUCTOR_CLOSES_FILE=1) will close() again after the lock
  // releases, but close() on an already-closed FsFile is a no-op. See SdFat
  // issue #518 and the HAL note in CLAUDE.md.
  ~Impl() {
    HalStorage::StorageLock lock;
    file.close();
  }
  FsFile file;
};

HalFile::HalFile() = default;
HalFile::HalFile(std::unique_ptr<Impl> impl) : impl(std::move(impl)) {}
HalFile::~HalFile() = default;
HalFile::HalFile(HalFile&&) = default;
HalFile& HalFile::operator=(HalFile&&) = default;

HalFile HalStorage::open(const char* path, const oflag_t oflag) {
  StorageLock lock;  // ensure thread safety for the duration of this function
  return HalFile(std::make_unique<HalFile::Impl>(SDCard.open(path, oflag)));
}

HalFile HalStorage::createExclusive(const char* path) {
  auto impl = makeUniqueNoThrow<HalFile::Impl>();
  if (!impl) return {};
  StorageLock lock;
  impl->file = SDCard.open(path, O_RDWR | O_CREAT | O_EXCL);
  return HalFile(std::move(impl));
}

bool HalStorage::mkdir(const char* path, const bool pFlag) { HAL_STORAGE_WRAPPED_CALL(mkdir, path, pFlag); }

bool HalStorage::exists(const char* path) { HAL_STORAGE_WRAPPED_CALL(exists, path); }

bool HalStorage::isDirectory(const char* path) {
  StorageLock lock;
  auto file = SDCard.open(path);
  return file && file.isDirectory();
}

bool HalStorage::remove(const char* path) { HAL_STORAGE_WRAPPED_CALL(remove, path); }
bool HalStorage::rename(const char* oldPath, const char* newPath) {
  HAL_STORAGE_WRAPPED_CALL(rename, oldPath, newPath);
}

bool HalStorage::replaceFile(const char* tmpPath, const char* path) {
  HAL_STORAGE_WRAPPED_CALL(replaceFile, tmpPath, path);
}

bool HalStorage::rmdir(const char* path) { HAL_STORAGE_WRAPPED_CALL(rmdir, path); }

bool HalStorage::openFileForRead(const char* moduleName, const char* path, HalFile& file) {
  StorageLock lock;  // ensure thread safety for the duration of this function
  FsFile fsFile;
  bool ok = SDCard.openFileForRead(moduleName, path, fsFile);
  file.impl.reset(new (std::nothrow) HalFile::Impl(std::move(fsFile)));
  return ok && file.impl != nullptr;
}

bool HalStorage::openFileForRead(const char* moduleName, const std::string& path, HalFile& file) {
  return openFileForRead(moduleName, path.c_str(), file);
}

// Inline in its callers, so that no frame holds the module name during the open.
[[gnu::always_inline]] inline bool HalStorage::openForPaint(const char* moduleName, const char* path, HalFile& file) {
  StorageLock lock;  // ensure thread safety for the duration of this function
  FsFile fsFile = SDCard.open(path, O_RDONLY);
  const bool ok = static_cast<bool>(fsFile);
  if (!ok) logReadOpenFailure(moduleName, path);
  file.impl.reset(new (std::nothrow) HalFile::Impl(std::move(fsFile)));
  return ok && file.impl != nullptr;
}

bool HalStorage::openFontFile(const char* path, HalFile& file) { return openForPaint("SDCF", path, file); }

bool HalStorage::openPageJpeg(const char* path, HalFile& file) { return openForPaint("JPG", path, file); }

bool HalStorage::openPagePicture(const char* moduleName, const char* path, HalFile& file) {
  return openForPaint(moduleName, path, file);
}

bool HalStorage::openFileForWrite(const char* moduleName, const char* path, HalFile& file) {
  StorageLock lock;  // ensure thread safety for the duration of this function
  // The SDK open can truncate the destination. Reserve the wrapper first.
  std::unique_ptr<HalFile::Impl> impl(new (std::nothrow) HalFile::Impl(FsFile{}));
  const bool ok = impl && SDCard.openFileForWrite(moduleName, path, impl->file);
  file.impl = std::move(impl);
  return ok;
}

bool HalStorage::openFileForWrite(const char* moduleName, const std::string& path, HalFile& file) {
  return openFileForWrite(moduleName, path.c_str(), file);
}

bool HalStorage::openFileForWrite(const char* moduleName, const String& path, HalFile& file) {
  return openFileForWrite(moduleName, path.c_str(), file);
}

bool HalStorage::removeDir(const char* path) { HAL_STORAGE_WRAPPED_CALL(removeDir, path); }

// HalFile implementation
// Allow doing file operations while ensuring thread safety via HalStorage's mutex.
// Please keep the list below in sync with the HalFile.h header

#define HAL_FILE_WRAPPED_CALL(method, ...) \
  HalStorage::StorageLock lock;            \
  assert(impl != nullptr);                 \
  return impl->file.method(__VA_ARGS__);

#define HAL_FILE_FORWARD_CALL(method, ...) \
  assert(impl != nullptr);                 \
  return impl->file.method(__VA_ARGS__);

void HalFile::flush() { HAL_FILE_WRAPPED_CALL(flush, ); }
size_t HalFile::getName(char* name, size_t len) { HAL_FILE_WRAPPED_CALL(getName, name, len); }
size_t HalFile::size() { HAL_FILE_FORWARD_CALL(size, ); }              // already thread-safe, no need to wrap
size_t HalFile::fileSize() { HAL_FILE_FORWARD_CALL(fileSize, ); }      // already thread-safe, no need to wrap
uint64_t HalFile::fileSize64() { HAL_FILE_FORWARD_CALL(fileSize, ); }  // already thread-safe, no need to wrap
#if CONFIG_IDF_TARGET_ESP32C3
uint32_t HalFile::sourceIdentity() {
  HalStorage::StorageLock lock;
  auto& file = impl->file;
  uint16_t date = 0, time = 0;
  file.getModifyDateTime(&date, &time);
  const uint64_t size = file.fileSize();
  const uint32_t identity[]{static_cast<uint32_t>(file.firstCluster()), static_cast<uint32_t>(size),
                            static_cast<uint32_t>(size >> 32), (static_cast<uint32_t>(date) << 16) | time};
  return esp_rom_crc32_le(0, reinterpret_cast<const uint8_t*>(identity), sizeof(identity));
}
#endif
uint32_t HalFile::modificationTime() {
  HalStorage::StorageLock lock;
  uint16_t date = 0;
  uint16_t time = 0;
  if (!impl || !impl->file.getModifyDateTime(&date, &time) || date == 0) return 0;
  return (static_cast<uint32_t>(date) << 16) | time;
}
bool HalFile::seek(size_t pos) { HAL_FILE_WRAPPED_CALL(seekSet, pos); }
bool HalFile::seek64(uint64_t pos) { HAL_FILE_WRAPPED_CALL(seekSet, pos); }
bool HalFile::seekCur(int64_t offset) { HAL_FILE_WRAPPED_CALL(seekCur, offset); }
bool HalFile::seekSet(size_t offset) { HAL_FILE_WRAPPED_CALL(seekSet, offset); }
bool HalFile::truncate(const uint64_t length) { HAL_FILE_WRAPPED_CALL(truncate, length); }
int HalFile::available() const { HAL_FILE_WRAPPED_CALL(available, ); }
size_t HalFile::position() const { HAL_FILE_WRAPPED_CALL(position, ); }
bool HalFile::hasReadError() const {
  // FatFile and ExFatFile both use bit 1 for a latched read error.
  HalStorage::StorageLock lock;
  return impl && (impl->file.getError() & 0x02);
}
int HalFile::read(void* buf, size_t count) { HAL_FILE_WRAPPED_CALL(read, buf, count); }
int HalFile::read() { HAL_FILE_WRAPPED_CALL(read, ); }
size_t HalFile::write(const uint8_t* buf, size_t count) { HAL_FILE_WRAPPED_CALL(write, buf, count); }
size_t HalFile::write(const void* buf, size_t count) { HAL_FILE_WRAPPED_CALL(write, buf, count); }
size_t HalFile::write(uint8_t b) { HAL_FILE_WRAPPED_CALL(write, b); }
bool HalFile::rename(const char* newPath) { HAL_FILE_WRAPPED_CALL(rename, newPath); }
bool HalFile::isDirectory() const { HAL_FILE_FORWARD_CALL(isDirectory, ); }  // already thread-safe, no need to wrap
void HalFile::rewindDirectory() { HAL_FILE_WRAPPED_CALL(rewindDirectory, ); }
bool HalFile::close() { HAL_FILE_WRAPPED_CALL(close, ); }
HalFile HalFile::openNextFile() {
  HalStorage::StorageLock lock;
  assert(impl != nullptr);
  return HalFile(std::make_unique<Impl>(impl->file.openNextFile()));
}
bool HalFile::isOpen() const { return impl != nullptr && impl->file.isOpen(); }  // already thread-safe, no need to wrap
HalFile::operator bool() const { return isOpen(); }
