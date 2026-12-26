#include <Arduino.h>
#include <HalStorage.h>
#include <LibraryBuilder.h>
#include <Logging.h>
#include <WString.h>
#include <esp_heap_caps.h>
#include <esp_random.h>
#include <time.h>
#include <xp_plugin.h>

#include <cstdio>
#include <cstring>
#include <memory>
#include <new>
#include <string>
#include <vector>

#include "BookCacheUtils.h"
#include "PluginEvents.h"
#include "PluginLocations.h"
#include "components/UITheme.h"

extern GfxRenderer renderer;

namespace {

XpPluginSpan span(const std::string& s) { return {reinterpret_cast<const uint8_t*>(s.data()), s.size()}; }
XpPluginSpan span(const char* s) { return {reinterpret_cast<const uint8_t*>(s), s ? strlen(s) : 0}; }
constexpr const char* OUTBOX_NAME = "/events.jsonl";
// Drop-oldest wholesale: a plugin that is never drained must not grow a file
// forever, and by the time 4KB of events piled up the old ones describe stale
// state anyway.
constexpr size_t MAX_OUTBOX_BYTES = XP_PLUGIN_MAX_OUTBOX_BYTES;
constexpr size_t MAX_MANIFEST_SIZE = 8 * 1024;
constexpr size_t MAX_EVENT_LINE = XP_PLUGIN_MAX_EVENT_LINE;

// Static subscription table: one slot per installed plugin that declares an
// "events" section. Rebuilt by refreshSubscriptions(); sized for a full
// plugin list screen, not a marketplace.
constexpr size_t MAX_EVENT_PLUGINS = XP_PLUGIN_MAX_EVENT_PLUGINS;
using Subscriber = XpPluginSubscriber;
static_assert(static_cast<size_t>(pluginevents::Event::COUNT) == XP_PLUGIN_EVENT_COUNT);
Subscriber subscribers[MAX_EVENT_PLUGINS]{};
std::string outboxPath(const Subscriber& sub) { return std::string(sub.dir) + OUTBOX_NAME; }

}  // namespace

namespace {
using MetadataDocument = std::string;
static_assert(sizeof(MetadataDocument) <= sizeof(XpPluginMetadataStorage));
static_assert(alignof(MetadataDocument) <= alignof(XpPluginMetadataStorage));

bool readMetadataDocument(const char* path, std::string& raw) {
  constexpr size_t MAX_BYTES = 2048;
  HalFile file;
  if (!Storage.openFileForRead("PHTP", path, file) || file.isDirectory()) return false;
  const size_t size = file.fileSize();
  if (size == 0 || size > MAX_BYTES) return false;
  if (heap_caps_get_largest_free_block(MALLOC_CAP_8BIT) < size + 512) {
    LOG_ERR("PHTP", "readFileToString OOM: %u bytes for %s", static_cast<unsigned>(size), path);
    return false;
  }
  raw.resize(size);
  if (file.read(raw.data(), size) != static_cast<int32_t>(size)) return false;
  file.close();
  return true;
}
}  // namespace

extern "C" bool xp_native_plugin_metadata(XpPluginMetadataStorage* storage, const char* path, XpPluginBuffer* bytes) {
  if (!path) {
    reinterpret_cast<MetadataDocument*>(storage)->~MetadataDocument();
    return false;
  }
  auto& value = *new (storage) MetadataDocument;
  if (!readMetadataDocument(path, value)) {
    value.~MetadataDocument();
    return false;
  }
  *bytes = {reinterpret_cast<uint8_t*>(value.data()), value.size()};
  return true;
}

namespace pluginevents {

void refreshSubscriptions() { refreshSubscriptions(PluginLocations::scanPlugins()); }
namespace {
using Entries = std::vector<PluginLocations::Entry>;
struct SubscriptionContext {
  const Entries& entries;
  std::string raw;
};
XpPluginSubscriptionOps subscriptionOps(SubscriptionContext& context) {
  static const XpPluginSubscriptionOps opsCallbacks{
      nullptr,
      [](void* p) { return static_cast<SubscriptionContext*>(p)->entries.size(); },
      [](void* p, size_t i) { return static_cast<SubscriptionContext*>(p)->entries[i].hasDevice; },
      [](void* p, size_t i) { return span(static_cast<SubscriptionContext*>(p)->entries[i].name); },
      [](void* p, size_t i) { return span(static_cast<SubscriptionContext*>(p)->entries[i].dir); },
      [](void* p, size_t i) {
        auto& c = *static_cast<SubscriptionContext*>(p);
        return Storage.readBoundedFile("PEVT", c.entries[i].dir + "/device.json", MAX_MANIFEST_SIZE, c.raw)
                   ? span(c.raw)
                   : XpPluginSpan{};
      },
      [](void* p) { std::string{}.swap(static_cast<SubscriptionContext*>(p)->raw); },
      [](void* p, uint32_t event, size_t i, size_t value, XpPluginSpan key) {
        const auto& c = *static_cast<const SubscriptionContext*>(p);
        switch (static_cast<XpPluginSubscriptionDiagnostic>(event)) {
          case XP_PLUGIN_SUB_FULL:
            LOG_ERR("PEVT", "subscription table full; ignoring %s", c.entries[i].name.c_str());
            break;
          case XP_PLUGIN_SUB_LONG:
            LOG_ERR("PEVT", "plugin name/path too long for events; ignoring %s", c.entries[i].name.c_str());
            break;
          case XP_PLUGIN_SUB_UNKNOWN:
            LOG_DBG("PEVT", "%s: unknown event '%.*s' ignored", c.entries[i].name.c_str(), static_cast<int>(key.len),
                    reinterpret_cast<const char*>(key.data));
            break;
          case XP_PLUGIN_SUB_INVALID_META:
            LOG_ERR("PEVT", "%.*s require_meta is not a string; handler ignored", static_cast<int>(key.len),
                    reinterpret_cast<const char*>(key.data));
            break;
          case XP_PLUGIN_SUB_ADDED:
            LOG_DBG("PEVT", "%s subscribes mask=0x%02x", c.entries[i].name.c_str(), static_cast<unsigned>(value));
            break;
        }
      }};
  auto ops = opsCallbacks;
  ops.ctx = &context;
  return ops;
}
struct Refresh {
  Entries entries;
  SubscriptionContext context{entries, {}};
};
}  // namespace

void refreshSubscriptions(const Entries& entries) {
  SubscriptionContext context{entries, {}};
  auto ops = subscriptionOps(context);
  xp_plugin_subscriptions(subscribers, &ops);
}

XpPluginSubscriber* prepareSubscriptions(void* storage, size_t count, XpPluginSubscriptionOps* ops) {
  static_assert(sizeof(Refresh) <= 96 * sizeof(uintptr_t) && alignof(Refresh) <= alignof(uintptr_t));
  auto& entries = *static_cast<Entries*>(storage);
  entries.resize(count);
  auto kept = std::move(entries);
  entries.~Entries();
  *ops = subscriptionOps((new (storage) Refresh{std::move(kept)})->context);
  return subscribers;
}

void releaseSubscriptions(void* storage) { static_cast<Refresh*>(storage)->~Refresh(); }
const XpPluginSubscriber* subscriptionView() { return subscribers; }

bool anySubscriber(Event e) { return xp_plugin_any(subscribers, static_cast<uint32_t>(e)); }
uint8_t subscriptionMask(const char* plugin) { return xp_plugin_mask(subscribers, span(plugin)); }
namespace {
XpPluginSpan readQueue(void* p, const Subscriber* sub) {
  auto& raw = *static_cast<std::string*>(p);
  std::string{}.swap(raw);
  if (!Storage.readBoundedFile("PEVT", outboxPath(*sub), MAX_OUTBOX_BYTES + MAX_EVENT_LINE, raw)) return {};
  return span(raw);
}

}  // namespace

bool wantsConnectAny() {
  std::string contents;
  const XpPluginConnectOps ops{&contents, readQueue};
  return xp_plugin_wants_connect(subscribers, &ops);
}

namespace {
struct Context {
  String line;
};
struct AppendContext {
  const Subscriber& sub;
  const std::string path;
  const String& line;
  HalFile file;
};
static_assert(sizeof(Context) <= sizeof(XpPluginEventStorage));
static_assert(alignof(Context) <= alignof(XpPluginEventStorage));
static_assert(sizeof(AppendContext) <= sizeof(XpPluginAppendStorage));
static_assert(alignof(AppendContext) <= alignof(XpPluginAppendStorage));
static const XpPluginEmitOps emitCallbacks{
    nullptr,
    [](void*) {
      static const uint32_t nonce = esp_random();
      return nonce;
    },
    [](void*) { return static_cast<int64_t>(time(nullptr)); },
    [](void* p, XpPluginSpan bytes) {
      return static_cast<Context*>(p)->line.concat(reinterpret_cast<const char*>(bytes.data), bytes.len) != 0;
    },
    nullptr,
    [](void*, size_t size) { LOG_ERR("PEVT", "event line too large (%u); dropped", static_cast<unsigned>(size)); }};
}  // namespace

void eventAppend(XpPluginAppendStorage* storage, void* event, const Subscriber* sub, XpPluginOps* ops) {
  if (!ops) {
    reinterpret_cast<AppendContext*>(storage)->~AppendContext();
    return;
  }
  ops->ctx = new (storage) AppendContext{*sub, outboxPath(*sub), static_cast<Context*>(event)->line, {}};
  ops->call = [](void* p, uint32_t operation, uint64_t argument) -> uint64_t {
    auto& c = *static_cast<AppendContext*>(p);
    switch (static_cast<XpPluginAppendOp>(operation)) {
      case XP_PLUGIN_FILE_OPEN:
        c.file = Storage.open(c.path.c_str(), O_WRONLY | O_CREAT | O_APPEND);
        return c.file && c.file.isOpen();
      case XP_PLUGIN_FILE_CLOSE:
        c.file.close();
        break;
      case XP_PLUGIN_FILE_REMOVE:
        Storage.remove(c.path.c_str());
        break;
      case XP_PLUGIN_FILE_SIZE:
        return c.file.fileSize64();
      case XP_PLUGIN_FILE_WRITE:
        return c.file.write(reinterpret_cast<const uint8_t*>(c.line.c_str()), c.line.length());
      case XP_PLUGIN_FILE_TRUNCATE:
        c.file.truncate(argument);
        break;
      case XP_PLUGIN_FILE_FLUSH:
        c.file.flush();
        break;
      case XP_PLUGIN_FILE_OPEN_ERROR:
        LOG_ERR("PEVT", "%s: outbox open failed", c.sub.name);
        break;
      case XP_PLUGIN_FILE_CAP:
        LOG_DBG("PEVT", "%s: outbox over cap, dropped", c.sub.name);
        break;
      case XP_PLUGIN_FILE_SHORT:
        LOG_ERR("PEVT", "%s: short outbox append; event dropped", c.sub.name);
        break;
    }
    return 0;
  };
}

XpPluginSequence* eventCodec(XpPluginEventStorage* storage, XpPluginEmitOps* ops) {
  if (!ops) {
    reinterpret_cast<Context*>(storage)->~Context();
    return nullptr;
  }
  static XpPluginSequence sequence{};
  auto& context = *new (storage) Context;
  *ops = emitCallbacks;
  ops->ctx = &context;
  return &sequence;
}

void emit(const Event e, const Var* vars, const size_t varCount) {
  if (!anySubscriber(e)) return;
  XpPluginEventStorage storage;
  XpPluginEmitOps ops;
  auto* sequence = eventCodec(&storage, &ops);
  ops.append = [](void* event, const Subscriber* sub, size_t size) {
    XpPluginAppendStorage file;
    XpPluginOps fileOps;
    eventAppend(&file, event, sub, &fileOps);
    xp_plugin_append(&fileOps, size);
    eventAppend(&file, nullptr, nullptr, nullptr);
  };
  static_assert(sizeof(Var) == sizeof(XpPluginVar));
  static_assert(offsetof(Var, key) == offsetof(XpPluginVar, key));
  static_assert(offsetof(Var, value) == offsetof(XpPluginVar, value));
  xp_plugin_emit(subscribers, sequence, static_cast<uint32_t>(e), reinterpret_cast<const XpPluginVar*>(vars), varCount,
                 &ops);
  eventCodec(&storage, nullptr);
}

void drain(GfxRenderer* display, size_t lines, DrainLimits limits) {
  xp_event_drain(display != nullptr, lines, limits.maxAttempts, limits.maxElapsedMs);
}
}  // namespace pluginevents

extern "C" {
uint32_t xp_event_now() { return millis(); }
const XpPluginSubscriber* xp_event_table() { return subscribers; }
XpPluginSpan xp_event_file(void* storage, const char* path, size_t limit) {
  static_assert(sizeof(std::string) <= 8 * sizeof(uintptr_t) && alignof(std::string) <= 8);
  if (!path) {
    std::destroy_at(static_cast<std::string*>(storage));
    return {};
  }
  auto& value = *new (storage) std::string;
  return Storage.readBoundedFile(limit == 2048 ? "PHTP" : "PEVT", path, limit, value) ? span(value) : XpPluginSpan{};
}
bool xp_event_write(const char* path, XpPluginSpan data) {
  String text;
  return text.concat(reinterpret_cast<const char*>(data.data), data.len) && Storage.writeFile(path, text);
}
bool xp_event_exists(const char* path) { return Storage.exists(path); }
void xp_event_remove(const char* path) { Storage.remove(path); }
bool xp_event_rename(const char* from, const char* to) { return Storage.rename(from, to); }
void xp_event_denied(const char* path, bool manifest) {
  if (manifest) {
    LOG_ERR("PHTP", "Manifest file not allowed: %s", path);
  } else {
    LOG_ERR("PEVT", "unsafe download dest rejected: %s", path);
  }
}
void xp_event_restore_error(const char* path) { LOG_ERR("PEVT", "restore of %s failed", path); }
void xp_event_finished(const XpPluginSubscriber* sub, bool failed, bool stalled) {
  if (failed) {
    LOG_ERR("PEVT", "%s: outbox rewrite failed", sub->name);
  }
  LOG_DBG("PEVT", "%s: drained (stalled=%d)", sub->name, stalled);
}
void xp_event_commit(const char* path) { sleepImageChanged(path); }
const XpLibraryIo* xp_event_library(void* storage, uint8_t** dirty) { return library::dirtyServices(storage, dirty); }
}
