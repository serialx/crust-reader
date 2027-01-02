// Adapt the application's existing move-only file type. The Rust task owns
// all cursors and performs recovery, sync and replacement as one request.
#include <HalStorage.h>

#include <climits>
#include <new>

extern "C" uint64_t board_file(uint32_t, uintptr_t, const void*, size_t, uint64_t);
namespace {
enum FileOp : uint32_t {
  Open,
  Exists,
  Directory,
  Make,
  Remove,
  Rename,
  Replace,
  Capacity,
  Next,
  Close,
  Read,
  Write,
  Flush,
  Seek,
  Truncate,
  Position,
  Size,
  Error,
  IsDir,
  Name,
  Move,
  Atomic,
  Modification,
  Cluster,
  Used
};
uint64_t file(FileOp op, uintptr_t slot = 0, const void* p = nullptr, size_t n = 0, uint64_t arg = 0) {
  return board_file(op, slot, p, n, arg);
}
bool pathOp(FileOp op, const char* path, const char* other = nullptr, bool option = false) {
  return path && file(op, 0, path, uintptr_t(other), option) == 1;
}
}  // namespace
class HalFile::Impl {
 public:
  size_t slot = 0;
  bool close() { return !slot || file(Close, std::exchange(slot, 0)) == 1; }
  ~Impl() { close(); }
};
HalStorage HalStorage::instance;
HalStorage::HalStorage() = default;
HalFile::HalFile() = default;
HalFile::HalFile(std::unique_ptr<Impl> p) : impl(std::move(p)) {}
HalFile::~HalFile() = default;
HalFile::HalFile(HalFile&&) = default;
HalFile& HalFile::operator=(HalFile&&) = default;
bool HalFile::isOpen() const { return impl && impl->slot; }
HalFile::operator bool() const { return isOpen(); }
bool HalFile::close() { return !impl || impl->close(); }
void HalFile::flush() {
  if (isOpen() && file(Flush, impl->slot) != 1) writeError = 1;
}
size_t HalFile::getName(char* out, size_t cap) {
  auto n = isOpen() ? file(Name, impl->slot, out, cap) : 0;
  return n < cap ? n : 0;
}
uint64_t HalFile::fileSize64() { return isOpen() ? file(Size, impl->slot) : 0; }
size_t HalFile::size() { return fileSize64(); }
size_t HalFile::fileSize() { return size(); }
#if CONFIG_IDF_TARGET_ESP32C3
uint32_t HalFile::sourceIdentity() {
  if (!isOpen()) return 0;
  const uint64_t size = fileSize64();
  const uint32_t words[]{uint32_t(file(Cluster, impl->slot)), uint32_t(size), uint32_t(size >> 32), modificationTime()};
  return esp_rom_crc32_le(0, reinterpret_cast<const uint8_t*>(words), sizeof(words));
}
#endif
uint32_t HalFile::modificationTime() { return isOpen() ? file(Modification, impl->slot) : 0; }
bool HalFile::seek64(uint64_t pos) { return isOpen() && file(Seek, impl->slot, nullptr, 0, pos) == 1; }
bool HalFile::seek(size_t pos) { return seek64(pos); }
bool HalFile::seekSet(size_t pos) { return seek64(pos); }
bool HalFile::seekCur(int64_t distance) { return isOpen() && seek64(file(Position, impl->slot) + distance); }
bool HalFile::truncate(uint64_t length) { return isOpen() && file(Truncate, impl->slot, nullptr, 0, length) == 1; }
int HalFile::available() const {
  if (!isOpen()) return 0;
  auto pos = file(Position, impl->slot);
  auto size = file(Size, impl->slot);
  return pos < size ? std::min<uint64_t>(INT_MAX, size - pos) : 0;
}
size_t HalFile::position() const { return isOpen() ? file(Position, impl->slot) : 0; }
bool HalFile::hasReadError() const { return !isOpen() || file(Error, impl->slot) != 0; }
int HalFile::read(void* data, size_t n) { return isOpen() && (data || !n) ? int(file(Read, impl->slot, data, n)) : -1; }
int HalFile::read() {
  uint8_t b;
  return read(&b, 1) == 1 ? b : -1;
}
size_t HalFile::write(const uint8_t* data, size_t n) {
  auto len = isOpen() && (data || !n) ? file(Write, impl->slot, data, n) : 0;
  if (len != n) writeError = 1;
  return len <= n ? len : 0;
}
size_t HalFile::write(const void* data, size_t n) { return write(static_cast<const uint8_t*>(data), n); }
size_t HalFile::write(uint8_t b) { return write(&b, 1); }
bool HalFile::rename(const char* path) {
  if (!isOpen() || file(Move, impl->slot, path) != 1) return false;
  impl->slot = 0;
  return true;
}
bool HalFile::isDirectory() const { return isOpen() && file(IsDir, impl->slot) == 1; }
void HalFile::rewindDirectory() { seek(0); }
HalFile HalFile::openNextFile() {
  if (!isOpen()) return {};
  std::unique_ptr<Impl> next(new (std::nothrow) Impl);
  if (!next) return {};
  auto id = file(Next, impl->slot);
  if (id == UINT64_MAX || !id) return {};
  next->slot = id;
  return HalFile(std::move(next));
}
HalFile HalStorage::open(const char* path, oflag_t flags) {
  if (!path) return {};
  std::unique_ptr<HalFile::Impl> handle(new (std::nothrow) HalFile::Impl);
  if (!handle) return {};
  unsigned mode = (flags & O_CREAT ? 1 : 0) | (flags & O_EXCL ? 2 : 0) | (flags & O_TRUNC ? 4 : 0) |
                  (flags & O_AT_END ? 8 : 0) | (flags & (O_RDWR | O_WRONLY) ? 16 : 0) | (flags & O_APPEND ? 32 : 0);
  auto id = file(Open, 0, path, 0, mode);
  if (!id || id == UINT64_MAX) return {};
  handle->slot = id;
  return HalFile(std::move(handle));
}
HalFile HalStorage::createExclusive(const char* path) { return open(path, O_RDWR | O_CREAT | O_EXCL); }
bool HalStorage::exists(const char* p) { return pathOp(Exists, p); }
bool HalStorage::isDirectory(const char* p) { return pathOp(Directory, p); }
bool HalStorage::mkdir(const char* p, bool parents) { return pathOp(Make, p, nullptr, parents); }
bool HalStorage::ensureDirectoryExists(const char* p) { return isDirectory(p) || mkdir(p); }
bool HalStorage::remove(const char* p) { return pathOp(Remove, p); }
bool HalStorage::rmdir(const char* p) { return pathOp(Remove, p, nullptr, true); }
bool HalStorage::rename(const char* a, const char* b) { return pathOp(Rename, a, b); }
bool HalStorage::replaceFile(const char* a, const char* b) { return pathOp(Replace, a, b); }
uint64_t HalStorage::sdTotalBytes() { return file(Capacity); }
bool HalStorage::sdUsedBytes(uint64_t& used) {
  used = file(Used);
  return used != UINT64_MAX;
}
bool HalStorage::removeDir(const char* p) {
  if (!p || !*p || !strcmp(p, "/")) return false;
  auto dir = open(p);
  if (!dir || !dir.isDirectory()) return false;
  while (auto item = dir.openNextFile()) {
    char name[256];
    if (!item.getName(name, sizeof(name))) return false;
    auto child = std::string(p) + "/" + name;
    bool directory = item.isDirectory();
    item.close();
    if (!(directory ? removeDir(child.c_str()) : remove(child.c_str()))) return false;
  }
  dir.close();
  return rmdir(p);
}
bool HalStorage::openFileForRead(const char*, const char* path, HalFile& out) {
  out = open(path);
  return bool(out);
}
bool HalStorage::openFileForRead(const char* m, const std::string& p, HalFile& out) {
  return openFileForRead(m, p.c_str(), out);
}
bool HalStorage::openFileForWrite(const char*, const char* path, HalFile& out) {
  out = open(path, O_RDWR | O_CREAT | O_TRUNC);
  return bool(out);
}
bool HalStorage::openFileForWrite(const char* m, const std::string& p, HalFile& out) {
  return openFileForWrite(m, p.c_str(), out);
}
bool HalStorage::openFileForWrite(const char* m, const GuestText& p, HalFile& out) {
  return openFileForWrite(m, p.c_str(), out);
}
bool HalStorage::openFontFile(const char* path, HalFile& out) { return openFileForRead("FONT", path, out); }
bool HalStorage::openPageJpeg(const char* path, HalFile& out) { return openFileForRead("JPEG", path, out); }
bool HalStorage::openPagePicture(const char* m, const char* path, HalFile& out) {
  return openFileForRead(m, path, out);
}
bool HalStorage::writeFileAtomic(const char* path, const uint8_t* bytes, size_t n) {
  return path && (bytes || !n) && file(Atomic, uintptr_t(path), bytes, n) == 1;
}
bool HalStorage::writeFile(const char* path, const GuestText& text) {
  return writeFileAtomic(path, reinterpret_cast<const uint8_t*>(text.data()), text.size());
}
bool HalStorage::readBoundedFile(const char*, const std::string& path, size_t cap, std::string& out) {
  out.clear();
  auto f = open(path.c_str());
  if (!f || f.isDirectory()) return false;
  size_t size = f.size();
  if (!size || size > cap || heap_caps_get_largest_free_block(MALLOC_CAP_8BIT) < size + 512) return false;
  out.resize(size);
  if (f.read(out.data(), size) == int(size)) return true;
  out.clear();
  return false;
}
GuestText HalStorage::readFile(const char* path) {
  std::string s;
  readBoundedFile("SD", path, SIZE_MAX, s);
  return GuestText(std::move(s));
}
bool HalStorage::readFileToStream(const char* path, Print& out, size_t chunk) {
  auto f = open(path);
  uint8_t buf[256];
  if (!f || !chunk) return false;
  for (;;) {
    int n = f.read(buf, std::min(chunk, sizeof(buf)));
    if (n <= 0) return n == 0;
    if (out.write(buf, n) != size_t(n)) return false;
  }
}
