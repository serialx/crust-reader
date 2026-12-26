#include <xp_web.h>

#include <algorithm>
#include <array>
#include <cassert>
#include <cstdarg>
#include <cstdio>
#include <cstdlib>
#include <cstring>
#include <memory>
#include <string>
#include <utility>
#include <vector>

#include "PluginEvents.h"
#include "PluginLocations.h"

namespace {
void record(const char* format, ...) {
  va_list args;
  va_start(args, format);
  std::vprintf(format, args);
  va_end(args);
  std::putchar('\n');
}

#define LOG_DBG(tag, fmt, ...) record("debug " tag " " fmt, ##__VA_ARGS__)
#define LOG_ERR(tag, fmt, ...) record("error " tag " " fmt, ##__VA_ARGS__)

struct {
  bool pluginsEnabled;
} SETTINGS;

bool refuseHolder;
#ifdef RUST_SCAN
extern "C" size_t xp_test_reserve_size();
bool webHolder, rawRows;
#endif
// No unbounded allocation is faulted in the native standard library. These
// refusals cover the owner’s checked Rust allocations and web holder only.
size_t allocation, failAt;
bool refuse(size_t n) {
#ifdef RUST_SCAN
  if (std::exchange(webHolder, false)) return refuseHolder;
  if (n == xp_test_reserve_size()) record("reserve 8");
#endif
  if (++allocation != failAt) return false;
  record("refused %zu", allocation);
  return true;
}

constexpr unsigned JS = 1, DEVICE = 2, MANIFEST = 4, QUARANTINE = 8, CHANGE = 16;
constexpr auto VALID = R"({"events":{"reader.open":{"connect":true},"sleep.enter":{}}})";
enum class Kind { Folder, File, MissingName };
enum class Read { Good, Open, Directory, Short, Heap };
struct Child {
  std::string name;
  unsigned flags;
  std::string body = VALID;
  Kind kind = Kind::Folder;
  Read read = Read::Good;
  unsigned samples = 0;
};
struct Root {
  bool open = true, directory = true;
  std::vector<Child> children;
};
std::array<Root, 3> roots;

// Handles own an ID, including the failed open and end-of-directory sentinel.
// Moves only transfer ownership. Record releases at their real position.
struct HalFile {
  int root = -1, index = -1;
  size_t cursor = 0;
  HalFile() = default;
  HalFile(int r, int entry) : root(r), index(entry) {}
  HalFile(const HalFile&) = delete;
  HalFile& operator=(HalFile&& source) {
    release();
    root = std::exchange(source.root, -1);
    index = source.index;
    cursor = source.cursor;
    return *this;
  }
  void release() {
    if (root >= 0) record("close %d %d", root, index);
  }
  ~HalFile() { release(); }
  explicit operator bool() const { return index < 0 ? roots[root].open : size_t(index) < roots[root].children.size(); }
  bool isDirectory() const {
    const bool ok = index < 0 ? roots[root].directory : roots[root].children[index].kind != Kind::File;
    record("directory %d %d %d", root, index, ok);
    return ok;
  }
  HalFile openNextFile() {
    record("next %d %zu", root, cursor);
    return HalFile(root, static_cast<int>(cursor++));
  }
  size_t getName(char* out, size_t cap) const {
    const auto& child = roots[root].children[index];
    assert(cap == 128);
    record("name %d %d %zu", root, index, child.name.size());
    if (child.kind == Kind::MissingName) return 0;
    const auto n = std::min(cap, child.name.size());
    std::memcpy(out, child.name.data(), n);
    if (n < cap) out[n] = 0;
    return n;
  }
};

struct {
  HalFile open(const char* path) {
    for (int i = 0; i < 3; ++i) {
      if (std::strcmp(path, xp_plugin_roots[i])) continue;
      record("open %s", path);
      return HalFile(i, -1);
    }
    std::abort();
  }
  Child& lookup(const std::string& path) {
    const auto prefix = path.substr(0, path.rfind('/'));
    for (int i = 0; i < 3; ++i) {
      for (auto& c : roots[i].children) {
        if (prefix == std::string(xp_plugin_roots[i]) + "/" + c.name) return c;
      }
    }
    std::abort();
  }
  bool exists(const std::string& path) {
    auto& c = lookup(path);
    bool result = false;
    if (path.ends_with("/.installing")) {
      result = c.flags & QUARANTINE;
      if (++c.samples > 1 && (c.flags & CHANGE)) result = !result;
    } else if (path.ends_with("/plugin.js")) {
      result = c.flags & JS;
    } else if (path.ends_with("/device.json")) {
      result = c.flags & DEVICE;
    } else {
      assert(path.ends_with("/manifest.json"));
      result = c.flags & MANIFEST;
    }
    record("probe %s %d", path.c_str(), result);
    return result;
  }
  bool readBoundedFile(const char* tag, const std::string& path, size_t cap, std::string& out) {
    // The synthetic path bounds do not have to be possible SD names.
    if (path == std::string(63, 'd') + "/device.json") {
      record("read boundary");
      out = VALID;
      return true;
    }
    const auto& child = lookup(path);
    assert(cap == 8192 && path.ends_with("/device.json") && !std::strcmp(tag, "PEVT"));
    assert(out.empty());
    record("read %s %zu %d", path.c_str(), child.body.size(), int(child.read));
    if (child.read == Read::Short) out = child.body.substr(0, child.body.size() / 2);
    if (child.read != Read::Good || child.body.empty() || child.body.size() > cap) return false;
    out = child.body;
    return true;
  }
} Storage;
}  // namespace

// Only the Rust host allocator uses these calls. The recorder uses libc.
extern "C" void* heap_caps_malloc(size_t n, uint32_t) { return refuse(n) ? nullptr : std::malloc(n); }
extern "C" void* heap_caps_aligned_alloc(size_t align, size_t n, uint32_t) {
  void* p = nullptr;
  if (refuse(n) || posix_memalign(&p, align, n)) return nullptr;
  return p;
}
extern "C" void* heap_caps_realloc(void* ptr, size_t n, uint32_t) { return refuse(n) ? nullptr : std::realloc(ptr, n); }
extern "C" void heap_caps_free(void* ptr) { std::free(ptr); }

#ifdef RUST_SCAN
#include "Candidate.inc"
#else
#include <observed.inc>
#endif

extern "C" bool observe(uint8_t, bool);
extern "C" void reply(uint16_t status, const uint8_t* data, size_t n) {
  record("reply %u %.*s", unsigned(status), int(n), reinterpret_cast<const char*>(data));
}
extern "C" void row(const XpWebPluginEntry* e) {
  record("web %.*s %.*s %d%d%d", int(e->name.len), reinterpret_cast<const char*>(e->name.data), int(e->dir.len),
         reinterpret_cast<const char*>(e->dir.data), e->js, e->device, e->manifest);
}

namespace {
void table() {
  const auto* subs = pluginevents::subscriptionView();
  for (unsigned i = 0; i < XP_PLUGIN_MAX_EVENT_PLUGINS; ++i) {
    const auto& s = subs[i];
    record("slot %u %s %s %u %u %u %u %u %u %u", i, s.name, s.dir, unsigned(s.mask), unsigned(s.connect_mask),
           s.meta_key_hash[0], s.meta_key_hash[1], s.meta_key_hash[2], s.meta_key_hash[3], s.meta_key_hash[4]);
  }
  const XpPluginEmitOps hooks{
      nullptr,
      [](void*) -> uint32_t {
        record("nonce");
        return 7;
      },
      [](void*) -> int64_t {
        record("time");
        return 11;
      },
      [](void*, XpPluginSpan) { return true; },
      [](void*, const XpPluginSubscriber* subscriber, size_t) { record("append %s", subscriber->name); },
      [](void*, size_t) { std::abort(); }};
  XpPluginSequence sequence{};
  for (unsigned event = 0; event <= XP_PLUGIN_EVENT_COUNT; ++event) {
    record("event %u %d", event, xp_plugin_any(subs, event));
    xp_plugin_emit(subs, &sequence, event, nullptr, 0, &hooks);
    record("sequence %u", sequence.sequence);
  }
}

enum Flow { Recovery, Settings, Web, Boot, Raw, Limits };
size_t run(Flow flow, bool enabled = true, size_t fault = 0) {
  SETTINGS.pluginsEnabled = enabled;
  for (auto& root : roots)
    for (auto& child : root.children) child.samples = 0;
  allocation = 0;
  failAt = fault;
  record("case %d %d %zu", int(flow), enabled, fault);
#ifdef RUST_SCAN
  rawRows = flow == Raw;
  webHolder = flow == Web;
  if (flow == Boot) {
    xp_plugin_refresh(enabled);
  } else {
    const int result = xp_test_scan(flow, enabled, visit);
    if (result == 503) record("reply 503 {\"error\":\"out of memory\"}");
    if (flow == Recovery) record("recovery %d", result);
  }
#else
  switch (flow) {
    case Boot:
      pluginevents::refreshSubscriptions();
      break;
    case Raw:
      for (const auto& e : PluginLocations::scanPluginsOnDisk())
        record("raw %s %s %d%d%d", e.name.c_str(), e.dir.c_str(), e.hasPluginJs, e.hasDevice, e.hasManifest);
      break;
    case Limits:
      pluginevents::refreshSubscriptions(
          {{"short", std::string(63, 'd'), false, true, false}, {"long", std::string(64, 'd'), false, true, false}});
      break;
    case Recovery:
      record("recovery %d", observe(Recovery, enabled));
      break;
    default:
      observe(flow, enabled);
  }
#endif
  const auto attempts = allocation;
  failAt = 0;
  if (flow == Boot || flow == Settings || flow == Limits) table();
  record("end %zu", attempts);
  return attempts;
}

void all() {
  run(Boot);
  run(Settings);
  run(Web);
  run(Raw, false);
  run(Recovery, false);
}
}  // namespace

int main() {
  static_assert(sizeof(XpPluginLocationOps) == 7 * sizeof(uintptr_t));
  static_assert(sizeof(XpPluginSubscriptionOps) == 8 * sizeof(uintptr_t));
  static_assert(sizeof(XpWebPluginEntry) == 5 * sizeof(uintptr_t));
  run(Limits);
  roots[0].open = false;
  roots[1].directory = false;
  all();
  roots = {};
  roots[1].children = {{"single", DEVICE}};
  all();
  roots[0].children = {{".hidden", DEVICE},
                       {"leaf", JS, "", Kind::File},
                       {"", JS},
                       {"lost", DEVICE, "", Kind::MissingName},
                       {"empty", 0},
                       {"blocked", DEVICE | QUARANTINE},
                       {"first", DEVICE | JS | MANIFEST | CHANGE},
                       {"nested", 0}};
  roots[1].children = {{"empty", DEVICE}, {"blocked", JS}, {"next", MANIFEST}, {"first", DEVICE}, {"FIRST", JS}};
  roots[2].children = {{"web", JS},
                       {std::string(127, 'x'), DEVICE},
                       {std::string(128, 'y'), DEVICE},
                       {std::string(23, 'u'), DEVICE},
                       {std::string(24, 'v'), DEVICE}};
  all();
  run(Settings, false);
  run(Boot);
  run(Boot, false);
  run(Web, false);
  refuseHolder = true;
  run(Web);
  refuseHolder = false;
  roots = {};
  roots[0].children = {{"empty", 0}};
  roots[1].children = {{"empty", MANIFEST | QUARANTINE}};
  all();
  for (auto flag : {JS, DEVICE, MANIFEST}) {
    roots[0].children = {{"first", flag | QUARANTINE}, {"unseen", JS}};
    run(Recovery, false);
  }
  roots = {};
  auto& children = roots[0].children;
  for (auto fault : {Read::Open, Read::Directory, Read::Short, Read::Heap})
    children.push_back({"bad" + std::to_string(int(fault)), DEVICE, VALID, Kind::Folder, fault});
  children.push_back({"zero", DEVICE, ""});
  children.push_back({"syntax", DEVICE, "{"});
  for (size_t size : {8192, 8193}) {
    std::string blob = VALID;
    blob.resize(size, ' ');
    children.push_back({"size" + std::to_string(size), DEVICE, blob});
  }
  children.push_back(
      {"events", DEVICE,
       R"({"events":{"future":{},"reader.open":{"require_meta":3},"reader.exit":{"require_meta":"keep"},"book.downloaded":{"connect":true}}})"});
  all();
  roots = {};
  // Escaped keys and metadata take the decoder's allocating path.
  children.push_back(
      {"escaped", DEVICE, R"({"events":{"reader.\u006fpen":{"require_meta":"\u0061bc"},"reader.exit":{}}})"});
  children.push_back({"next", DEVICE});
  for (auto flow : {Boot, Settings}) {
    const size_t attempts = run(flow);
    assert(attempts > 1);
    for (size_t i = 1; i <= attempts; ++i) assert(run(flow, true, i) >= i);
  }
  roots = {};
  for (int i = 0; i < 11; ++i) {
    roots[i / 4].children.push_back({"subscription-name-" + std::to_string(i), DEVICE});
    if (i == 7) {
      all();
      roots[i / 4].children.push_back({"web", JS});
    }
  }
  all();
  for (auto flow : {Boot, Settings, Web, Raw, Recovery}) {
    const size_t attempts = run(flow);
    for (size_t i = 1; i <= attempts; ++i) assert(run(flow, true, i) >= i);
  }
}
