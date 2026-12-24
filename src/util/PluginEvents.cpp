#include "PluginEvents.h"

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
#include <optional>
#include <string>
#include <type_traits>
#include <vector>

#include "BookCacheUtils.h"
#include "PluginDrainBudget.h"
#include "PluginHttp.h"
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

void connectBuffer(void* p, XpPluginConnectOps* ops) {
  static_assert(sizeof(std::string) <= XP_PLUGIN_SLEEP_WORDS * sizeof(void*) && alignof(std::string) <= 8);
  if (ops) {
    *ops = {new (p) std::string, readQueue};
  } else {
    std::destroy_at(static_cast<std::string*>(p));
  }
}

void drainBudget(void* p, size_t attempts, uint32_t elapsedMs) {
  static_assert(sizeof(DrainBudget) <= XP_PLUGIN_SLEEP_WORDS * sizeof(void*) && alignof(DrainBudget) <= 8);
  static_assert(std::is_trivially_destructible_v<DrainBudget>);
  new (p) DrainBudget(attempts, elapsedMs, []() -> uint32_t { return millis(); });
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

namespace {

// The manifest subset a drain needs: the handlers plus the token/config/auth
// vocabulary shared with the catalog browser.
struct DrainManifest {
  std::string tokenFile, tokenPath, configFile;
  std::string authType, authTokenPath;
  pluginhttp::RequestSpec authReq;
  struct Handler {
    int event = -1;
    pluginhttp::RequestSpec req;
    std::string toast;
    // "download" variant: the response streams to `dest` on SD (e.g. a fresh
    // sleep image) instead of being read as an acknowledgement.
    std::string dest;
    bool isDownload() const { return !dest.empty(); }
  };
  std::vector<Handler> handlers;
};

struct ManifestOutput {
  const Subscriber& sub;
  DrainManifest& out;
  DrainManifest::Handler handler;
};
XpPluginManifestOps manifestOutput(ManifestOutput& context) {
  using Context = ManifestOutput;
  return {&context,
          [](void* p, uint32_t field, XpPluginSpan value, bool relative) {
            auto& c = *static_cast<Context*>(p);
            const auto* text = reinterpret_cast<const char*>(value.data);
            std::string* fields[] = {&c.out.tokenFile,     &c.out.tokenPath, &c.out.configFile, &c.out.authType,
                                     &c.out.authTokenPath, &c.handler.toast, &c.handler.dest};
            if (relative)
              *fields[field] = std::string(c.sub.dir) + "/" + std::string(text, value.len).c_str();
            else
              fields[field]->assign(text, value.len);
          },
          [](void* p, uint32_t field, XpPluginRequest* output) {
            auto& c = *static_cast<Context*>(p);
            *output = pluginhttp::requestOutput(field == 0 ? c.out.authReq : c.handler.req);
          },
          [](void* p, size_t n) { static_cast<Context*>(p)->out.handlers.reserve(n); },
          [](void* p, int32_t event) {
            auto& h = static_cast<Context*>(p)->handler;
            h = DrainManifest::Handler{};
            h.event = event;
          },
          [](void* p) {
            auto& c = *static_cast<Context*>(p);
            c.out.handlers.push_back(std::move(c.handler));
          }};
}

struct RequestScratch {
  const pluginhttp::RequestSpec* spec = nullptr;
  pluginhttp::Headers headers;
  std::string dest, tmp, bak, url, body;
};

struct Delivery {
  const DrainManifest& mf;
  std::string& token;
  const pluginhttp::Headers& config;
  GfxRenderer* renderer;
  DrainBudget* attempts;
  // The outbox owns these two: a toast outlives the pass that delivered its line.
  pluginhttp::Headers& meta;
  std::string& message;
  std::function<bool()> shouldAbort{};
  const DrainManifest::Handler* handler = nullptr;
  char timestamp[16]{};
  std::string metadataFile{}, id{}, pattern{}, value{}, minted{};
  std::optional<RequestScratch> request{};

  static void* expand(void* p, uint32_t field, size_t index) {
    auto& c = *static_cast<Delivery*>(p);
    switch (static_cast<XpPluginTemplate>(field)) {
      case XP_PLUGIN_HEADER:
        return &c.request->headers.emplace_back(c.request->spec->headers[index]).second;
      case XP_PLUGIN_DESTINATION:
        return &(c.request->dest = c.handler->dest);
      case XP_PLUGIN_BODY:
        return &(c.request->body = c.request->spec->body);
      case XP_PLUGIN_URL:
        return &(c.request->url = c.request->spec->url);
      case XP_PLUGIN_MESSAGE:
        return &(c.message = c.handler->toast);
    }
    return nullptr;
  }

  static uint64_t install(void* p, uint32_t operation, uint64_t) {
    auto& r = *static_cast<Delivery*>(p)->request;
    switch (static_cast<XpPluginInstallOp>(operation)) {
      case XP_PLUGIN_INSTALL_EXISTS:
        return Storage.exists(r.dest.c_str());
      case XP_PLUGIN_INSTALL_REMOVE_BACKUP:
        if (r.bak.empty()) r.bak = r.dest + ".bak";
        Storage.remove(r.bak.c_str());
        break;
      case XP_PLUGIN_INSTALL_BACKUP:
        return Storage.rename(r.dest.c_str(), r.bak.c_str());
      case XP_PLUGIN_INSTALL_RENAME:
        return Storage.rename(r.tmp.c_str(), r.dest.c_str());
      case XP_PLUGIN_INSTALL_RESTORE:
        return Storage.rename(r.bak.c_str(), r.dest.c_str());
      case XP_PLUGIN_INSTALL_REMOVE_TEMP:
        Storage.remove(r.tmp.c_str());
        break;
      case XP_PLUGIN_INSTALL_COMMIT:
        sleepImageChanged(r.dest.c_str());
        break;
      case XP_PLUGIN_INSTALL_RESTORE_ERROR:
        LOG_ERR("PEVT", "restore of %s failed", r.dest.c_str());
        break;
    }
    return 0;
  }

  static uint64_t operation(void* p, uint32_t operation, uint64_t arg) {
    auto& c = *static_cast<Delivery*>(p);
    switch (static_cast<XpPluginDeliveryOp>(operation)) {
      case XP_PLUGIN_DELIVERY_ATTEMPT:
        return !c.attempts || c.attempts->beginAttempt();
      case XP_PLUGIN_DELIVERY_HEADERS: {
        auto& r = c.request.emplace();
        r.spec = arg ? &c.mf.authReq : &c.handler->req;
        r.headers.reserve(r.spec->headers.size());
        return r.spec->headers.size();
      }
      case XP_PLUGIN_DELIVERY_SENT:
        std::string{}.swap(c.request->url);
        std::string{}.swap(c.request->body);
        break;
      case XP_PLUGIN_DELIVERY_RELEASE:
        c.request.reset();
        break;
      case XP_PLUGIN_DELIVERY_REJECTED:
        LOG_ERR("PEVT", "unsafe download dest rejected: %s", c.request->dest.c_str());
        break;
      case XP_PLUGIN_DELIVERY_ACCEPT_TOKEN:
        c.token = c.minted;
        std::string{}.swap(c.minted);
        break;
      case XP_PLUGIN_DELIVERY_FINISH:
        pluginhttp::Headers{}.swap(c.meta);
        std::string{}.swap(c.id);
        std::string{}.swap(c.message);
        std::string{}.swap(c.minted);
        break;
    }
    return 0;
  }

  XpPluginDelivery services(const XpPluginInputs& inputs) {
    if (attempts && attempts->hasDeadline()) shouldAbort = [this] { return !attempts->timeAvailable(); };
    return {&inputs,
            span(mf.authType),
            span(mf.authReq.url),
            &metadataFile,
            &id,
            &pattern,
            &value,
            &minted,
            {this, operation},
            {this, install},
            mf.handlers.size(),
            [](void* p, size_t i) -> int32_t { return static_cast<Delivery*>(p)->mf.handlers[i].event; },
            [](void* p, size_t i, int64_t ts, bool* download, bool* toast) {
              auto& c = *static_cast<Delivery*>(p);
              c.handler = &c.mf.handlers[i];
              *download = c.handler->isDownload();
              *toast = c.renderer && !c.handler->toast.empty();
              snprintf(c.timestamp, sizeof(c.timestamp), "%lld", static_cast<long long>(ts));
              return span(c.timestamp);
            },
            [](void* p, bool metadata, size_t i, XpPluginSpan* key, XpPluginSpan* value) {
              const auto& c = *static_cast<const Delivery*>(p);
              const auto& pairs = metadata ? c.meta : c.config;
              if (i >= pairs.size()) return false;
              *key = span(pairs[i].first);
              *value = span(pairs[i].second);
              return true;
            },
            expand,
            [](void* p, size_t pos, size_t len, XpPluginSpan value) {
              static_cast<std::string*>(p)->replace(pos, len, reinterpret_cast<const char*>(value.data), value.len);
            },
            library::dirtyServices};
  }
};

// Stays on the stack below a toast. Keep scratch for one step or line out of it.
struct Outbox {
  const Subscriber& sub;
  GfxRenderer* renderer;
  std::string path, raw;
  DrainManifest manifest;
  // Between file reads buffer holds the expanded toast.
  std::string token, buffer;
  pluginhttp::Headers config, meta;
  DrainBudget* attempts;
};

bool available(void* attempts) { return !attempts || static_cast<DrainBudget*>(attempts)->available(); }

void removeQueue(void* p) { Storage.remove(static_cast<Outbox*>(p)->path.c_str()); }

const XpPluginDrainOps* file(void* p, const Subscriber* sub, void* display, void* attempts) {
  static_assert(sizeof(Outbox) <= XP_PLUGIN_OUTBOX_WORDS * sizeof(void*) && alignof(Outbox) <= 8);
  if (!sub) {
    static_cast<Outbox*>(p)->~Outbox();
    return nullptr;
  }
  new (p) Outbox(Outbox{*sub,
                        static_cast<GfxRenderer*>(display),
                        outboxPath(*sub),
                        {},
                        {},
                        {},
                        {},
                        {},
                        {},
                        static_cast<DrainBudget*>(attempts)});
  static constexpr XpPluginDrainOps ops{[](void* p) { return available(static_cast<Outbox*>(p)->attempts); },
                                        removeQueue,
                                        [](void* p, size_t pos) {
                                          const auto& c = *static_cast<const Outbox*>(p);
                                          return pluginhttp::saveTextFile(c.path.c_str(), c.raw.c_str() + pos);
                                        },
                                        [](void* p, uint32_t event, bool stalled) {
                                          const auto& subscriber = static_cast<Outbox*>(p)->sub;
                                          switch (static_cast<XpPluginDrainDiagnostic>(event)) {
                                            case XP_PLUGIN_DRAIN_REWRITE:
                                              LOG_ERR("PEVT", "%s: outbox rewrite failed", subscriber.name);
                                              break;
                                            case XP_PLUGIN_DRAIN_FINISHED:
                                              LOG_DBG("PEVT", "%s: drained (stalled=%d)", subscriber.name, stalled);
                                              break;
                                          }
                                        }};
  return &ops;
}

// Outlined: its locals would stay below the toast.
[[gnu::noinline]] void releaseLine(Outbox& c) {
  pluginhttp::Headers{}.swap(c.meta);
  std::string{}.swap(c.buffer);
}

// A toast ends at its first zero byte.
XpPluginSpan toast(void* p, bool shown) {
  auto& c = *static_cast<Outbox*>(p);
  if (!shown) return span(c.buffer.c_str());
  releaseLine(c);
  return {};
}

void delivery(void* storage, void* p, const XpPluginInputs* inputs, XpPluginDelivery* ops) {
  // Rust's Storage is 8-byte aligned, but some hosts require 16 for std::function.
  // Derive the same address from the original buffer on construction and destruction.
  constexpr size_t capacity = XP_PLUGIN_DELIVERY_WORDS * sizeof(void*);
  constexpr size_t padding = alignof(Delivery) > 8 ? alignof(Delivery) - 8 : 0;
  static_assert(sizeof(Delivery) + padding <= capacity);
  if constexpr (padding != 0) {
    size_t space = capacity;
    std::align(alignof(Delivery), sizeof(Delivery), storage, space);
  }
  if (!ops) {
    static_cast<Delivery*>(storage)->~Delivery();
    return;
  }
  auto& c = *static_cast<Outbox*>(p);
  auto* d = new (storage) Delivery(Delivery{c.manifest, c.token, c.config, c.renderer, c.attempts, c.meta, c.buffer});
  *ops = d->services(*inputs);
}

bool transport(void* storage, void* p, uint32_t kind, XpPluginTransport* ops) {
  if (!ops) {
    pluginhttp::releaseExchange(storage);
    return false;
  }
  auto& c = *static_cast<Delivery*>(p);
  auto& r = *c.request;
  const auto transfer = static_cast<XpPluginTransfer>(kind);
  const bool download = transfer == XP_PLUGIN_DOWNLOAD;
  if (download) r.tmp = r.dest + ".part";
  return pluginhttp::prepareExchange(storage, r.url, r.spec->method, r.body, r.headers,
                                     download ? r.tmp.c_str() : nullptr, c.shouldAbort,
                                     transfer == XP_PLUGIN_MINT ? span(c.mf.authTokenPath) : XpPluginSpan{}, *ops);
}

constexpr XpPluginOutbox outboxServices() {
  return {subscribers,
          &::renderer,
          available,
          file,
          [](void* p) {
            auto& c = *static_cast<Outbox*>(p);
            if (!Storage.exists(c.path.c_str()) ||
                !Storage.readBoundedFile("PEVT", c.path, MAX_OUTBOX_BYTES + MAX_EVENT_LINE, c.raw))
              return XpPluginSpan{};
            return span(c.raw);
          },
          [](void* p, void* storage, XpPluginManifestOps* ops) {
            static_assert(sizeof(ManifestOutput) <= XP_PLUGIN_MANIFEST_WORDS * sizeof(void*) &&
                          alignof(ManifestOutput) <= 8);
            auto& c = *static_cast<Outbox*>(p);
            if (!Storage.readBoundedFile("PEVT", std::string(c.sub.dir) + "/device.json", MAX_MANIFEST_SIZE, c.buffer))
              return XpPluginSpan{};
            *ops = manifestOutput(*new (storage) ManifestOutput{c.sub, c.manifest, {}});
            return span(c.buffer);
          },
          [](void* p, void* storage) {
            static_cast<ManifestOutput*>(storage)->~ManifestOutput();
            std::string{}.swap(static_cast<Outbox*>(p)->buffer);
          },
          [](void* p) { return static_cast<Outbox*>(p)->manifest.handlers.size(); },
          [](void* p, XpPluginInputs* inputs) {
            auto& c = *static_cast<Outbox*>(p);
            *inputs = {&pluginhttp::files,     &c.buffer, &c.manifest.tokenFile, span(c.manifest.tokenPath),
                       &c.manifest.configFile, &c.token};
          },
          pluginhttp::readToken,
          [](void* p, bool metadata, size_t n) -> void* {
            auto& pairs = metadata ? static_cast<Delivery*>(p)->meta : static_cast<Outbox*>(p)->config;
            pairs.reserve(n);
            return &pairs;
          },
          [](void* p, bool key) -> void* {
            auto& pairs = *static_cast<pluginhttp::Headers*>(p);
            return key ? &pairs.emplace_back().first : &pairs.back().second;
          },
          [](void* p, bool metadata) {
            for (auto& kv : *static_cast<pluginhttp::Headers*>(p))
              kv.first = (metadata ? "{meta." : "{cfg.") + kv.first + "}";
          },
          delivery,
          toast,
          transport,
          connectBuffer,
          drainBudget};
}
}  // namespace

void drain(GfxRenderer* renderer, const size_t maxEvents, const DrainLimits limits) {
  DrainBudget attempts{limits.maxAttempts, limits.maxElapsedMs, []() -> uint32_t { return millis(); }};
  xp_plugin_drain_all(renderer, maxEvents, limits.maxAttempts || limits.maxElapsedMs ? &attempts : nullptr);
}

}  // namespace pluginevents

const XpPluginOutbox XP_PLUGIN_OUTBOX = pluginevents::outboxServices();
