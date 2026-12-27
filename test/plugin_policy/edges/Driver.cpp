#include <xp_hal.h>
#include <xp_plugin_physical.h>

#include <cassert>
#include <cstdarg>
#include <cstdio>
#include <cstring>
#include <memory>
#include <sizes.inc>
#include <string>
#include <transfer.inc>
#include <utility>
#include <vector>

#include "BuiltinReaderFonts.h"

void record(const char* fmt, ...) {
  va_list args;
  va_start(args, fmt);
  vprintf(fmt, args);
  va_end(args);
  putchar('\n');
}
#define LOG_ERR(tag, fmt, ...) record("error " tag " " fmt, ##__VA_ARGS__)
#define LOG_DBG(tag, fmt, ...) record("debug " tag " " fmt, ##__VA_ARGS__)
constexpr int O_WRONLY = 1, O_CREAT = 2, O_APPEND = 4, MALLOC_CAP_8BIT = 1;
struct Scenario {
  uint64_t bytes = 0;
  size_t largest = 65536;
  bool directory = false, shortIo = false, refuse = false;
  unsigned opens = 0, failOpen = 0, present = 3, failRemove = 0;
} io;
extern "C" size_t heap_caps_get_largest_free_block(int) {
  record("heap %zu", io.largest);
  return io.largest;
}
uint32_t esp_random() {
  record("random");
  return 0xabc00123;
}
int64_t sample(std::nullptr_t) {
  record("clock");
  return -7;
}
struct String : std::string {
  bool concat(const char* data, size_t n) {
    if (io.refuse) {
      record("refuse");
      return false;
    }
    append(data, n);
    return true;
  }
};
struct HalFile {
  bool live = false;
  HalFile() = default;
  HalFile(HalFile&& f) : live(std::exchange(f.live, false)) {}
  HalFile& operator=(HalFile&& f) {
    assert(!live);
    live = std::exchange(f.live, false);
    return *this;
  }
  ~HalFile() {
    if (live) close();
  }
  explicit operator bool() const { return live; }
  bool isOpen() const { return live; }
  void close() {
    record("close");
    live = false;
  }
  bool isDirectory() {
    record("directory");
    return io.directory;
  }
  size_t fileSize() {
    record("size");
    return io.bytes;
  }
  uint64_t fileSize64() {
    record("size64");
    return io.bytes;
  }
  int32_t read(char* out, size_t n) {
    record("read %zu", n);
    memset(out, ' ', n);
    constexpr char content[] = R"({"ref":42})";
    if (n >= sizeof(content) - 1) memcpy(out, content, sizeof(content) - 1);
    return int32_t(n) - int(io.shortIo);
  }
  size_t write(const uint8_t* data, size_t n) {
    record("write %zu %.*s", n, int(n) - 1, reinterpret_cast<const char*>(data));
    assert(n && data[n - 1] == '\n');
    return n - io.shortIo;
  }
  void truncate(uint64_t n) { record("rollback %llu", static_cast<unsigned long long>(n)); }
  void flush() { record("flush"); }
};
struct {
  bool openFileForRead(const char* tag, const char* path, HalFile& f) {
    record("open %s %s", tag, path);
    return f.live = ++io.opens != io.failOpen;
  }
  HalFile open(const char* path, int flags) {
    assert(flags == (O_WRONLY | O_CREAT | O_APPEND));
    record("append %s", path);
    HalFile f;
    f.live = ++io.opens != io.failOpen;
    return f;
  }
  bool remove(const char* path) {
    record("unlink %s", path);
    return !io.failRemove;
  }
  unsigned bit(const char* path) { return path[1] == '.' ? 1 : 2; }
  bool exists(const char* path) {
    record("exists %s", path);
    return io.present & bit(path);
  }
  bool removeDir(const char* path) {
    record("remove %s", path);
    if (io.failRemove == bit(path)) return false;
    io.present &= ~bit(path);
    return true;
  }
} Storage;
struct {
  char sdFontFamilyName[180];
  uint8_t fontPointSize;
} SETTINGS;
namespace FontInstallCatalog {
constexpr auto FONTS_DIR_HIDDEN = "/.fonts", FONTS_DIR_VISIBLE = "/fonts";
}
namespace FontInstaller {
bool isValidFamilyName(const char* name) {
  record("validate");
  return name[0] != '!';
}
}  // namespace FontInstaller
#define time sample
#include <observed.inc>
#undef time
#ifdef CANDIDATE
#include "Candidate.inc"
#endif

void event(XpPluginSequence& seq, unsigned value, bool meta = false, size_t length = 0) {
  XpPluginSubscriber table[8] = {{"fixture", "/.plugins/fixture", 1}};
  if (meta) table[0].meta_key_hash[0] = 0x42f48402;
  std::string extra(length, 'z');
  const XpPluginVar vars[] = {{"book", "/book.xtc"}, {"data", extra.c_str()}};
#ifdef CANDIDATE
  if (xp_plugin_any(table, value)) {
    EventRequest request{table, &seq, value, vars};
    line(&request);
  }
#else
  XpPluginEventStorage event;
  XpPluginEmitOps ops;
  eventCodec(&event, &ops);
  ops.append = [](void* p, const XpPluginSubscriber* s, size_t size) {
    XpPluginAppendStorage storage;
    XpPluginOps file;
    eventAppend(&storage, p, s, &file);
    xp_plugin_append(&file, size);
    eventAppend(&storage, nullptr, nullptr, nullptr);
  };
  xp_plugin_emit(table, &seq, value, vars, 2, &ops);
  eventCodec(&event, nullptr);
#endif
  record("sequence %u", seq.sequence);
}
extern "C" void popup(XpDefinitionNativeTransfer* value, bool reject) {
  if (value) {
    assert(value->kind == XpDefinitionNativeTransfer::TextKind::Move && !value->html);
    auto text = std::move(*value->text.move);
    record("popup %s %zu", value->title->c_str(), text.size());
    if (reject) record("memory error");
  }
}
void readme(bool reject) {
#ifdef CANDIDATE
  transfer("/p/README.md", {reinterpret_cast<const uint8_t*>("Demo"), 4}, reject);
#else
  XpPluginReadmeStorage storage;
  auto* services = static_cast<const XpHalReadServices*>(
      physical.readme(&storage, "/p/README.md", {reinterpret_cast<const uint8_t*>("Demo"), 4}));
  auto* value =
      static_cast<XpDefinitionNativeTransfer*>(physical.readme_done(&storage, xp_hal_read_string(services, 16384)));
  popup(value, reject);
  physical.release_readme(&storage);
#endif
  record("release");
}
void family(const char* name, const char* active, unsigned size = 15) {
  strcpy(SETTINGS.sdFontFamilyName, active);
  SETTINGS.fontPointSize = size;
#ifdef CANDIDATE
  bool ok = FontInstaller::isValidFamilyName(name) && remove_roots(name);
#else
  bool save = true;
  bool ok = xp_web_family_remove(name, &save);
  if (save) record("save");
#endif
  record("result %d %u %s %u", int(ok), io.present, SETTINGS.sdFontFamilyName, SETTINGS.fontPointSize);
}
int main() {
  record("events");
  XpPluginSequence seq{UINT32_MAX};
  event(seq, 1);
  event(seq, 0);
  event(seq, 5);
  event(seq, 0);
  for (auto n : {4096ULL, 4097ULL, 0x100000005ULL}) {
    io = {.bytes = n, .shortIo = true};
    event(seq, 0);
  }
  io = {.failOpen = 1};
  event(seq, 0);
  io = {.bytes = 4097, .failOpen = 2};
  event(seq, 0);
  io = {.bytes = 4097, .failRemove = 1};
  event(seq, 0);
  io = {.refuse = true};
  event(seq, 0);
  io = {};
  event(seq, 0, false, 600);
  record("metadata");
  for (auto n : {0, 2048, 2049})
    for (auto margin : {511, 512}) {
      io = {.bytes = size_t(n), .largest = size_t(n + margin)};
      event(seq, 0, true);
    }
  io = {.bytes = 42, .shortIo = true};
  event(seq, 0, true);
  io = {.bytes = 42, .directory = true};
  event(seq, 0, true);
  io = {.failOpen = 1};
  event(seq, 0, true);
  record("readme");
  for (auto n : {0, 42, 16384, 16385})
    for (auto margin : {511, 512}) {
      io = {.bytes = size_t(n), .largest = size_t(n + margin)};
      readme(false);
    }
  io = {.bytes = 42};
  readme(true);
  io = {.bytes = 42, .shortIo = true};
  readme(false);
  io = {.directory = true};
  readme(false);
  io = {.failOpen = 1};
  readme(false);
  record("family");
  for (unsigned roots = 0; roots <= 3; ++roots)
    for (unsigned fail = 0; fail <= 2; ++fail) {
      io = {.present = roots, .failRemove = fail};
      family("Demo", "Demo");
    }
  for (const auto* active : {"demo", "Demo 2", "Dem", ""}) {
    io = {};
    family("Demo", active);
  }
  for (unsigned size : {1, 13, 16, 17, 244}) {
    io = {};
    family("Demo", "Demo", size);
  }
  io = {};
  family("!", "!");
  for (size_t n : {150, 151, 152, 153, 180}) {
    io = {};
    family(std::string(n, 'x').c_str(), "Demo");
  }
}
