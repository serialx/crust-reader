#include <HalStorage.h>
#include <HalWebSocket.h>
#include <xp_web_storage.h>

#include <new>

namespace {
HalFile& file(XpSdFileSlot* slot) {
  static_assert(sizeof(HalFile) <= sizeof(XpSdFileSlot));
  static_assert(alignof(HalFile) <= alignof(XpSdFileSlot));
  return *std::launder(reinterpret_cast<HalFile*>(slot));
}
}  // namespace

bool xp_web_sd_exists(const char* path) { return Storage.exists(path); }
bool xp_web_sd_directory(const char* path) { return Storage.isDirectory(path); }
bool xp_web_sd_mkdir(const char* path) { return Storage.mkdir(path); }
bool xp_web_sd_rmdir(const char* path) { return Storage.rmdir(path); }
bool xp_web_sd_remove(const char* path) { return Storage.remove(path); }
bool xp_web_sd_replace(const char* temporary, const char* path) { return Storage.replaceFile(temporary, path); }
void xp_web_sd_ensure(const char* path) { Storage.ensureDirectoryExists(path); }
bool xp_web_sd_open(XpSdFileSlot* slot, const char* path) {
  file(slot) = Storage.open(path);
  return bool(file(slot));
}
bool xp_web_sd_read_open(XpSdFileSlot* slot, const char* path) {
  return Storage.openFileForRead("WEB", path, file(slot));
}
bool xp_web_sd_create(XpSdFileSlot* slot, const char* path, const char* tag) {
  return Storage.openFileForWrite(tag, path, file(slot));
}
bool xp_web_sd_exclusive(XpSdFileSlot* slot, const char* path) {
  file(slot) = Storage.createExclusive(path);
  return bool(file(slot));
}
bool xp_web_sd_append(XpSdFileSlot* slot, const char* path) {
  file(slot) = Storage.open(path, O_RDWR | O_AT_END);
  return bool(file(slot));
}
bool xp_web_sd_opened(XpSdFileSlot* slot) { return bool(file(slot)); }
bool xp_web_sd_is_dir(XpSdFileSlot* slot) { return file(slot).isDirectory(); }
size_t xp_web_sd_size(XpSdFileSlot* slot) { return file(slot).size(); }
bool xp_web_sd_next(XpSdFileSlot* slot, XpSdFileSlot* entry) {
  file(entry) = file(slot).openNextFile();
  return bool(file(entry));
}
size_t xp_web_sd_name(XpSdFileSlot* slot, char* name, size_t capacity) { return file(slot).getName(name, capacity); }
size_t xp_web_sd_write(XpSdFileSlot* slot, const uint8_t* data, size_t size) { return file(slot).write(data, size); }
size_t xp_web_sd_available(XpSdFileSlot* slot) { return file(slot).available(); }
void xp_web_sd_flush(XpSdFileSlot* slot) { file(slot).flush(); }
bool xp_web_sd_close(XpSdFileSlot* slot) { return file(slot).close(); }

// The SDK owns one storage lock, its 256-byte buffer, backup lookup and
// watchdog cadence for this whole read. No call back into the application.
namespace {
class SocketPrint final : public Print {
 public:
  explicit SocketPrint(int fd) : fd(fd) {}
  size_t write(uint8_t byte) override { return write(&byte, 1); }
  size_t write(const uint8_t* data, size_t size) override {
    size_t sent = 0;
    unsigned retries = 10;
    while (sent < size && retries) {
      const int n = hal_web_send(fd, data + sent, size - sent, 1000);
      if (n > 0) {
        sent += static_cast<size_t>(n);
        retries = 10;
      } else if (n == static_cast<int>(HalWebError::Again) || n == 0) {
        --retries;
      } else {
        break;
      }
    }
    return sent;
  }

 private:
  int fd;
};
}  // namespace

bool hal_web_copy_file(int fd, const char* path) {
  SocketPrint stream(fd);
  return Storage.readFileToStream(path, stream);
}
