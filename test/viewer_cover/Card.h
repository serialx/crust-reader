// All paths belong to a private, in-memory volume. An allocation request at
// the HAL wrapper differs from the viewer's own buffer request.
using Bytes = std::vector<uint8_t>;
std::map<std::string, Bytes> files;
int fault, ordinal;
bool bands;
std::vector<int> failures;
enum class Outcome { Ok, Fail, Partial };
extern "C" bool resident() { return bands; }
extern "C" bool bad(int id) { return fault == id; }
extern "C" void event(const char* op, int a = 0, int b = 0) { std::printf("%s %d %d\n", op, a, b); }

Outcome point(const char* op, const char* path, size_t size = 0, const char* to = "-") {
  ++ordinal;
  Outcome how = Outcome::Ok;
  for (int n : failures) {
    if (n == ordinal) how = Outcome::Fail;
    if (n == -ordinal) how = Outcome::Partial;
  }
  std::printf("%s %s %zu %s #%d %d\n", op, path, size, to, ordinal, int(how));
  return how;
}
extern "C" bool failed(const char* op, size_t n) { return point(op, "-", n) != Outcome::Ok; }
void hex(const char* kind, const char* path, const void* src, size_t n) {
  constexpr char digits[] = "0123456789abcdef";
  std::string out;
  out.reserve(n * 2);
  for (size_t i = 0; i < n; ++i) {
    auto b = static_cast<const uint8_t*>(src)[i];
    out += digits[b >> 4];
    out += digits[b & 15];
  }
  std::printf("%s %s %zu %s\n", kind, path, n, out.empty() ? "-" : out.c_str());
}

struct BufferRequest {};
void* operator new[](size_t n, BufferRequest) noexcept {
  if (failed("buffer.alloc", n)) return nullptr;
  // Expose any lost value initialization in padding.
  void* p = ::operator new[](n, std::nothrow);
  if (p) std::memset(p, 0xa5, n);
  return p;
}
struct HandleRequest {};
void* operator new(size_t n, HandleRequest) noexcept {
  return failed("handle.alloc", n) ? nullptr : ::operator new(n, std::nothrow);
}
#include "array.inc"

constexpr int O_RDONLY = 1, O_RDWR = 2, O_CREAT = 4, O_TRUNC = 8;
struct FsFile {
  std::string path;
  size_t position = 0;
  FsFile() = default;
  explicit FsFile(const char* p) : path(p) {}
  FsFile(FsFile&& other) noexcept : path(std::exchange(other.path, {})), position(other.position) {}
  FsFile& operator=(FsFile&& other) noexcept {
    close();
    path = std::exchange(other.path, {});
    position = other.position;
    return *this;
  }
  ~FsFile() { close(); }
  explicit operator bool() const { return !path.empty(); }
  bool close() {
    if (path.empty()) return true;
    const bool ok = point("close", path.c_str()) == Outcome::Ok;
    path.clear();
    return ok;
  }
  size_t size() const {
    const size_t n = files.at(path).size();
    return point("size", path.c_str(), n) == Outcome::Ok ? n : 0;
  }
  int read(void* p, size_t n) {
    auto how = point("read", path.c_str(), n);
    if (how == Outcome::Fail) return -1;
    auto& data = files.at(path);
    size_t count = std::min(n, data.size() - position);
    if (how == Outcome::Partial && count) count /= 2;
    if (count) std::memcpy(p, data.data() + position, count);
    position += count;
    event("read.count", count);
    return int(count);
  }
  size_t write(const void* p, size_t n) {
    auto how = point("write", path.c_str(), n);
    size_t count = how == Outcome::Fail ? 0 : how == Outcome::Partial ? n - 1 : n;
    auto& data = files.at(path);
    auto* src = static_cast<const uint8_t*>(p);
    data.insert(data.end(), src, src + count);
    hex("bytes", path.c_str(), p, count);
    return count;
  }
};
struct Volume {
  FsFile open(const char* path, int flags) {
    const bool read = flags == O_RDONLY;
    if (point(read ? "open.read" : "open.write", path, flags) != Outcome::Ok) return {};
    if (read && !files.contains(path)) return {};
    if (flags & O_TRUNC) files[path].clear();
    return FsFile(path);
  }
  bool exists(const char* path) {
    return point("exists", path, files.contains(path)) == Outcome::Ok && files.contains(path);
  }
  bool remove(const char* path) { return point("remove", path) == Outcome::Ok && files.erase(path) != 0; }
  bool rename(const char* from, const char* to) {
    if (point("rename", from, 0, to) != Outcome::Ok || files.contains(to) || !files.contains(from)) return false;
    files[to] = std::move(files.at(from));
    files.erase(from);
    return true;
  }
} volume;

struct String : std::string {
  using std::string::string;
  String operator+(const char* suffix) const {
    if (failed("backup.name", length() + strlen(suffix))) return {};
    String copy = *this;
    copy.append(suffix);
    return copy;
  }
};
struct {
  explicit operator bool() const { return false; }
  void printf(const char*, ...) {}
} Serial;
int millis() { return 0; }
struct SDCardManager {
  bool initialized = true;
  Volume& vol() { return volume; }
  bool recoverWrittenFile(const char*);
  bool replaceFile(const char*, const char*);
  bool openFileForRead(const char*, const char*, FsFile&);
  bool openFileForWrite(const char*, const char*, FsFile&);
} SDCard;
#include "sd.inc"

class HalFile;
struct HalStorage {
  struct StorageLock {};
  bool exists(const char* p) { return volume.exists(p); }
  bool remove(const char* p) { return volume.remove(p); }
  bool replaceFile(const char* from, const char* to) { return SDCard.replaceFile(from, to); }
  bool openFileForRead(const char*, const char*, HalFile&);
  bool openFileForWrite(const char*, const char*, HalFile&);
} Storage;
class HalFile {
  friend struct HalStorage;
  class Impl;
  std::unique_ptr<Impl> impl;

 public:
  int read(void*, size_t);
  size_t write(const void*, size_t);
  size_t size() const;
  bool close();
};
#include "hal.inc"
int HalFile::read(void* out, size_t n) { return impl->file.read(out, n); }
size_t HalFile::write(const void* p, size_t n) { return impl->file.write(p, n); }
size_t HalFile::size() const { return impl->file.size(); }
bool HalFile::close() { return impl->file.close(); }

constexpr char pixelsPath[] = "/sleep.bmp.pxc.tmp";
HalFile pixels;
enum class Damage { None, Width, Height, Cut, Extra };
Damage damage;
extern "C" bool pxc_open(const char* path) { return Storage.openFileForWrite("IMG", path, pixels); }
extern "C" bool pxc_write(const uint8_t* p, size_t n) { return pixels.write(p, n) == n; }
extern "C" bool pxc_close() {
  bool ok = pixels.close();
  if (ok && damage != Damage::None) {
    auto& data = files.at(pixelsPath);
    event("damage", int(damage));
    switch (damage) {
      case Damage::None:
        break;
      case Damage::Width:
        data.at(0) ^= 1;
        break;
      case Damage::Height:
        data.at(2) ^= 1;
        break;
      case Damage::Cut:
        data.pop_back();
        break;
      case Damage::Extra:
        data.push_back(0xee);
        break;
    }
  }
  return ok;
}
extern "C" void pxc_abort() {
  pixels.close();
  Storage.remove(pixelsPath);
}

constexpr const char* entries[] = {"sleep_first.bmp", "keep.bmp", "sleep_other.BMP", "sleep_last.bmp"};
extern "C" bool cache_name(size_t i, uint8_t* out, size_t len) {
  if (failed("cache.next", i) || i >= std::size(entries)) return false;
  std::snprintf(reinterpret_cast<char*>(out), len, "%s", entries[i]);
  return true;
}
extern "C" void invalidate(const char* p, size_t len) { std::printf("invalidate %.*s\n", int(len), p); }
extern "C" void remove_file(const char* p) { Storage.remove(p); }
