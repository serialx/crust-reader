// The Settings table and clock already use the sampled board in documents.cpp.
#define xp_settings_set_timezone boardTimezone
#define xp_settings_board boardProbes
#define xp_settings_record boardRecord
#include "folders.h"

#include "SettingsBoard.cpp"
#include "boot.h"
#include "file_checks.h"

HalStorage HalStorage::instance;
HalStorage::HalStorage() = default;
class HalFile::Impl {
 public:
  Impl() { xp_native_sd_handle_init(&slot); }
  ~Impl() { xp_native_sd_handle_destroy(&slot); }
  XpSdFileSlot slot;
};
HalFile::HalFile() = default;
HalFile::~HalFile() = default;
HalFile::HalFile(HalFile&&) = default;
HalFile& HalFile::operator=(HalFile&&) = default;
HalFile::operator bool() const { return bool(impl); }
bool HalFile::isOpen() const { return bool(*this); }
size_t HalFile::write(uint8_t) { unserved("dictionary file write"); }
size_t HalFile::write(const uint8_t* bytes, size_t count) { return cardWrite(&impl->slot, bytes, count); }
bool HalFile::isDirectory() const { return impl && directoryIsFolder(&impl->slot); }
size_t HalFile::getName(char* name, size_t len) { return directoryName(&impl->slot, name, len); }
void HalFile::rewindDirectory() { directoryRewind(&impl->slot); }
size_t HalFile::position() const { return cardPosition(&impl->slot); }
bool HalFile::hasReadError() const { return impl && cardReadError(&impl->slot); }
bool HalFile::seek64(uint64_t pos) {
  call("HalFile::seek64");
  if (!seekSet(pos)) return false;
  // A second bad offset could still paint the same damaged-page message.
  check(position() == pos, "XTC seek offset");
  return true;
}
bool HalFile::seek(size_t pos) { return seekSet(pos); }
int HalFile::read(void* buf, size_t count) {
  const auto start = position();
  const auto result = xp_native_sd_file_read(&impl->slot, static_cast<uint8_t*>(buf), count);
  checkRead(fileSize64(), start, count, result);
  return result;
}
void HalFile::flush() { cardFlush(&impl->slot); }
bool HalFile::seekSet(size_t offset) {
  if (!cardSeek(&impl->slot, offset)) return false;
  checkSeek(offset, position());
  return true;
}
size_t HalFile::size() {
  call("HalFile::size");
  return static_cast<uint32_t>(fileSize64());
}
uint64_t HalFile::fileSize64() { return impl ? cardFileSize(&impl->slot) : 0; }
uint32_t HalFile::modificationTime() { return impl ? cardModified(&impl->slot) : 0; }
bool HalFile::close() {
  const bool closed = cardClose(&impl->slot);
  impl.reset();
  return closed;
}
HalFile HalFile::openNextFile() {
  HalFile entry;
  entry.impl = std::make_unique<Impl>();
  if (!directoryNext(&impl->slot, &entry.impl->slot)) entry.impl.reset();
  return entry;
}
HalFile HalStorage::open(const char* path, oflag_t mode) {
  if (mode != O_RDONLY) unserved("dictionary open mode");
  HalFile file;
  file.impl = std::make_unique<HalFile::Impl>();
  if (!xp_native_sd_directory_open(&file.impl->slot, path)) file.impl.reset();
  return file;
}
bool HalStorage::openFileForRead(const char*, const char* path, HalFile& file) {
  call("HalStorage::openFileForRead");
  file = open(path, O_RDONLY);
  return bool(file);
}
bool HalStorage::openFontFile(const char* path, HalFile& file) {
  call("HalStorage::openFontFile");
  return openFileForRead("SDCF", path, file);
}
bool HalStorage::openPageJpeg(const char* path, HalFile& file) {
  call("HalStorage::openPageJpeg");
  return openFileForRead("JPG", path, file);
}
bool HalStorage::openPagePicture(const char* module, const char* path, HalFile& file) {
  call("HalStorage::openPagePicture");
  return openFileForRead(module, path, file);
}
bool HalStorage::openFileForWrite(const char*, const char* path, HalFile& file) {
  call("HalStorage::openFileForWrite");
  file.impl = std::make_unique<HalFile::Impl>();
  if (!cardOpenWrite(&file.impl->slot, path)) file.impl.reset();
  return bool(file);
}
bool HalStorage::writeFileAtomic(const char* path, const uint8_t* bytes, size_t size) {
  return cardWriteAtomic(path, bytes, size);
}
bool HalStorage::exists(const char* path) { return cardExists(path); }

bool HalStorage::remove(const char* path) { return cardRemove(path); }
bool HalStorage::rename(const char* from, const char* to) { return cardRename(from, to); }
bool HalStorage::rmdir(const char* path) { return cardRmdir(path); }
bool HalStorage::removeDir(const char* path) { return cardRemoveTree(path); }

bool String::concat(const char* bytes, size_t size) {
  append(bytes, size);
  return true;
}

// Same String append as ObfuscationUtils.cpp, without the hardware key and base64 services.
extern "C" bool xp_store_append(String* dst, const uint8_t* data, size_t size) {
  return dst->concat(reinterpret_cast<const char*>(data), size);
}

#undef xp_store_mkdir
#undef xp_store_write
extern "C" void xp_store_mkdir();
extern "C" bool xp_store_write(const char*, const std::string*);
bool HalStorage::mkdir(const char* path, bool parents) {
  if (std::strcmp(path, "/.crosspoint")) return cardMkdir(path, parents);
  xp_store_mkdir();
  return exists(path);
}
bool HalStorage::writeFile(const char* path, const String& data) { return xp_store_write(path, &data); }

int HalFile::read() {
  uint8_t value;
  return read(&value, 1) == 1 ? value : -1;
}
bool HalFile::seekCur(int64_t delta) {
  const auto pos = position();
  const auto next = pos + static_cast<uint64_t>(delta);
  if ((delta < 0 && next > pos) || (delta > 0 && next < pos)) return false;
  return seek64(next);
}
