// Small device HAL for the two entries in the public boot seed. Link the
// same LibraryCard.cpp and BookPhysical.cpp as the mounted-volume driver.
#include <HalStorage.h>

static bool refuseRead;
void interruptRead() { refuseRead = true; }
extern "C" void prepare() {}
extern "C" void verifyFolders() {}

HalStorage HalStorage::instance;
HalStorage::HalStorage() = default;

class HalFile::Impl {
 public:
  const char* name = nullptr;
  size_t at = 0;
  bool error = false;
};

HalFile::HalFile() = default;
HalFile::HalFile(HalFile&&) = default;
HalFile::~HalFile() = default;
HalFile::operator bool() const { return bool(impl); }
size_t HalFile::write(uint8_t) { std::abort(); }
size_t HalFile::write(const uint8_t*, size_t) { std::abort(); }
bool HalFile::isDirectory() const { return !impl->name; }
size_t HalFile::getName(char* dst, size_t size) { return std::snprintf(dst, size, "%s", impl->name); }
void HalFile::rewindDirectory() { impl->at = 0; }
size_t HalFile::position() const { return impl->at; }
bool HalFile::hasReadError() const { return impl->error; }
bool HalFile::seekSet(size_t pos) {
  impl->at = pos;
  return true;
}
bool HalFile::close() {
  impl.reset();
  return true;
}

HalFile HalFile::openNextFile() {
  HalFile child;
  if (refuseRead) {
    refuseRead = false;
    impl->error = true;
  } else if (impl->at < 192) {
    child.impl = std::make_unique<Impl>();
    child.impl->name = impl->at == 0 ? "settings.json" : "state.json";
    impl->at = impl->at == 0 ? 128 : 192;
  }
  return child;
}

HalFile HalStorage::open(const char* path, oflag_t) {
  HalFile file;
  if (!std::strcmp(path, "/.crosspoint")) file.impl = std::make_unique<HalFile::Impl>();
  return file;
}
bool HalStorage::exists(const char* path) { return !std::strcmp(path, "/.crosspoint/settings.json"); }
bool HalStorage::remove(const char* path) { return !std::strcmp(path, "/.crosspoint/state.json"); }
bool HalStorage::rename(const char* from, const char* to) {
  return exists(from) && !std::strcmp(to, "/.crosspoint/moved.json");
}
bool HalStorage::rmdir(const char* path) { return !std::strcmp(path, "/empty"); }
bool HalStorage::removeDir(const char* path) { return !std::strcmp(path, "/cache"); }
