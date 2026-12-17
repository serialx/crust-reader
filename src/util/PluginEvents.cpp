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

#include <algorithm>
#include <cstdio>
#include <cstring>
#include <new>
#include <string>
#include <vector>

#include "BookCacheUtils.h"
#include "PluginDrainBudget.h"
#include "PluginHttp.h"
#include "PluginLocations.h"
#include "components/UITheme.h"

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
// Event handler responses are acknowledgements, not content.
constexpr size_t MAX_EVENT_RESPONSE = 8 * 1024;

// Static subscription table: one slot per installed plugin that declares an
// "events" section. Rebuilt by refreshSubscriptions(); sized for a full
// plugin list screen, not a marketplace.
constexpr size_t MAX_EVENT_PLUGINS = XP_PLUGIN_MAX_EVENT_PLUGINS;
using Subscriber = XpPluginSubscriber;
static_assert(static_cast<size_t>(pluginevents::Event::COUNT) == XP_PLUGIN_EVENT_COUNT);
Subscriber subscribers[MAX_EVENT_PLUGINS]{};
int eventFromName(const char* name) { return xp_plugin_event(span(name)); }

std::string outboxPath(const Subscriber& sub) { return std::string(sub.dir) + OUTBOX_NAME; }

std::string eventBook(pluginhttp::Value vars) {
  auto book = vars["book"].text();
  return book.empty() ? vars["path"].text() : book;
}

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
void refreshSubscriptions(const std::vector<PluginLocations::Entry>& entries) {
  struct Context {
    const std::vector<PluginLocations::Entry>& entries;
    std::string raw;
    pluginhttp::Value events, value;
    std::string name, metaKey;
    size_t cursor = 0, nextIndex = 0;
    const char* eventKey(size_t i) {
      if (i + 1 == nextIndex) return name.c_str();
      if (i < nextIndex) cursor = nextIndex = 0;
      pluginhttp::Value key;
      while (nextIndex <= i) {
        if (!events.pair(cursor, key, value)) return nullptr;
        ++nextIndex;
      }
      name = key.text();
      return name.c_str();
    }
  } context{entries, {}, {}, {}, {}, {}};
  static const XpPluginSubscriptionOps opsCallbacks{
      nullptr,
      [](void* p) { return static_cast<Context*>(p)->entries.size(); },
      [](void* p, size_t i) { return static_cast<Context*>(p)->entries[i].hasDevice; },
      [](void* p, size_t i) { return span(static_cast<Context*>(p)->entries[i].name); },
      [](void* p, size_t i) { return span(static_cast<Context*>(p)->entries[i].dir); },
      [](void* p, size_t i) {
        auto& c = *static_cast<Context*>(p);
        if (!Storage.readFileToString("PEVT", c.entries[i].dir + "/device.json", MAX_MANIFEST_SIZE, c.raw))
          return false;
        pluginhttp::Value doc;
        if (!doc.parse(c.raw)) return false;
        c.events = doc["events"];
        c.cursor = c.nextIndex = 0;
        return true;
      },
      [](void* p, size_t i) { return span(static_cast<Context*>(p)->eventKey(i)); },
      [](void* p, size_t i, bool* connect, XpPluginSpan* metaKey) {
        auto& c = *static_cast<Context*>(p);
        if (!c.eventKey(i)) return false;
        const auto value = c.value;
        const auto requireMeta = value["require_meta"];
        if (!requireMeta.isNull() && requireMeta.kind() != XP_JSON_STRING) {
          LOG_ERR("PEVT", "%s require_meta is not a string; handler ignored", c.eventKey(i));
          return false;
        }
        *connect = value["connect"].kind() == XP_JSON_TRUE;
        c.metaKey = requireMeta.text();
        *metaKey = span(c.metaKey);
        return true;
      },
      [](void* p) {
        auto& c = *static_cast<Context*>(p);
        c.events = {};
        c.value = {};
        std::string{}.swap(c.raw);
      },
      [](void* p, uint32_t event, size_t i, size_t value) {
        auto& c = *static_cast<Context*>(p);
        switch (static_cast<XpPluginSubscriptionDiagnostic>(event)) {
          case XP_PLUGIN_SUB_FULL:
            LOG_ERR("PEVT", "subscription table full; ignoring %s", c.entries[i].name.c_str());
            break;
          case XP_PLUGIN_SUB_LONG:
            LOG_ERR("PEVT", "plugin name/path too long for events; ignoring %s", c.entries[i].name.c_str());
            break;
          case XP_PLUGIN_SUB_UNKNOWN:
            LOG_DBG("PEVT", "%s: unknown event '%s' ignored", c.entries[i].name.c_str(), c.eventKey(value));
            break;
          case XP_PLUGIN_SUB_ADDED:
            LOG_DBG("PEVT", "%s subscribes mask=0x%02x", c.entries[i].name.c_str(), static_cast<unsigned>(value));
            break;
        }
      }};
  auto ops = opsCallbacks;
  ops.ctx = &context;
  xp_plugin_subscriptions(subscribers, &ops);
}

const XpPluginSubscriber* subscriptionView() { return subscribers; }

bool anySubscriber(Event e) { return xp_plugin_any(subscribers, static_cast<uint32_t>(e)); }
uint8_t subscriptionMask(const char* plugin) { return xp_plugin_mask(subscribers, span(plugin)); }
bool wantsConnectAny() {
  std::string contents;
  static const XpPluginConnectOps opsCallbacks{
      nullptr, [](void* p, const Subscriber* sub) {
        auto& raw = *static_cast<std::string*>(p);
        std::string{}.swap(raw);
        if (!Storage.readFileToString("PEVT", outboxPath(*sub), MAX_OUTBOX_BYTES + MAX_EVENT_LINE, raw))
          return XpPluginSpan{};
        return span(raw);
      }};
  auto ops = opsCallbacks;
  ops.ctx = &contents;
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

// False only when device.json cannot be read or parsed; a manifest that parses
// but declares no runnable handlers returns true with out.handlers empty.
bool loadDrainManifest(const Subscriber& sub, DrainManifest& out) {
  std::string raw;
  if (!Storage.readFileToString("PEVT", std::string(sub.dir) + "/device.json", MAX_MANIFEST_SIZE, raw)) return false;
  pluginhttp::Value doc;
  if (!doc.parse(raw)) return false;
  struct Context {
    const Subscriber& sub;
    DrainManifest& out;
    DrainManifest::Handler handler;
  } context{sub, out, {}};
  static const XpPluginManifestOps opsCallbacks{
      nullptr,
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
  auto ops = opsCallbacks;
  ops.ctx = &context;
  return xp_plugin_manifest(doc.view, &ops);
}

// {token}, {cfg.*}, {meta.*}, and {event.*} from the queued line's vars
// object. `config` and `meta` hold pre-built patterns ("{cfg.KEY}" /
// "{meta.KEY}") so the keys are not re-concatenated for every template.
std::string drainSubstituted(std::string tpl, const std::string& token, const pluginhttp::Headers& config,
                             const pluginhttp::Headers& meta, pluginhttp::Value vars, const long long ts,
                             const char* id) {
  char timestamp[16];
  snprintf(timestamp, sizeof(timestamp), "%lld", ts);
  struct Context {
    std::string& text;
    const pluginhttp::Headers& config;
    const pluginhttp::Headers& meta;
    pluginhttp::Value vars;
    std::string key, value;
    size_t cursor = 0;
  } context{tpl, config, meta, vars, {}, {}, 0};
  static const XpPluginSubstitutionOps opsCallbacks{
      nullptr,
      [](void* p, uint32_t group, size_t i, XpPluginSpan* key, XpPluginSpan* value) {
        auto& c = *static_cast<Context*>(p);
        if (group < 2) {
          const auto& pairs = group == 0 ? c.config : c.meta;
          if (i >= pairs.size()) return false;
          *key = span(pairs[i].first);
          *value = span(pairs[i].second);
        } else {
          if (i == 0) c.cursor = 0;
          pluginhttp::Value name, entry;
          if (!c.vars.pair(c.cursor, name, entry)) return false;
          c.key = name.text();
          c.value = pluginhttp::variantToString(entry);
          *key = span(c.key);
          *value = span(c.value);
        }
        return true;
      },
      [](void* p, XpPluginSpan key, XpPluginSpan value, bool event) {
        auto& c = *static_cast<Context*>(p);
        const XpPluginString text{&c.text, [](void* p) { return span(*static_cast<std::string*>(p)); },
                                  [](void* p, size_t pos, size_t len, XpPluginSpan value) {
                                    static_cast<std::string*>(p)->replace(
                                        pos, len, reinterpret_cast<const char*>(value.data), value.len);
                                  }};
        if (event) {
          const std::string pattern = "{event." + std::string(reinterpret_cast<const char*>(key.data), key.len) + "}";
          xp_plugin_substitute(&text, span(pattern), value, false);
        } else {
          xp_plugin_substitute(&text, key, value, false);
        }
      }};
  auto ops = opsCallbacks;
  ops.ctx = &context;
  xp_plugin_event_substitute(span(token), span(timestamp), span(id), &ops);
  return tpl;
}

// Replays one queued line. True = delivered (drop the line); false = transport
// or auth failure (keep it for the next drain). A line with no matching
// handler counts as delivered so a manifest edit can't wedge the queue.
// `token` is shared across the drain: a 401-minted refresh persists to the
// remaining lines instead of re-minting per line.
bool deliverLine(const DrainManifest& mf, const std::string& lineText, std::string& token,
                 const pluginhttp::Headers& config, GfxRenderer* renderer, DrainBudget& attempts) {
  pluginhttp::Value doc;
  const bool parsed =
      xp_plugin_saved_document(reinterpret_cast<const uint8_t*>(lineText.data()), lineText.size(), false, &doc.view);
  const size_t selected = xp_plugin_pick_handler(
      parsed, eventFromName(doc["e"].text().c_str()), mf.handlers.size(), const_cast<DrainManifest*>(&mf),
      [](void* p, size_t i) -> int32_t { return static_cast<DrainManifest*>(p)->handlers[i].event; });
  if (selected == SIZE_MAX) return true;
  const auto* handler = &mf.handlers[selected];

  pluginhttp::Value vars = doc["vars"];
  const long long ts = doc["ts"].integer(0LL);
  // Lines queued by pre-id firmware substitute {event.id} as empty.
  const auto id = doc["id"].text();

  // Book-scoped events expose the book's plugin sidecar ("<book>.meta.json",
  // flat fields written at download time) as {meta.*} variables, e.g. a
  // service book id for a sync handler.
  pluginhttp::Headers meta;
  const auto book = eventBook(vars);
  std::string metadataFile = book.empty() ? std::string{} : book + ".meta.json";

  struct DeliveryContext {
    const DrainManifest& mf;
    const DrainManifest::Handler& handler;
    std::string& token;
    const pluginhttp::Headers& config;
    pluginhttp::Headers& meta;
    const std::string& metadataFile;
    pluginhttp::Value vars;
    long long ts;
    const char* id;
    GfxRenderer* renderer;
    pluginhttp::Headers headers;
    std::string dest, minted;
    DrainBudget& attempts;
    std::function<bool()> shouldAbort;
    std::string substituted(const std::string& text) const {
      return drainSubstituted(text, token, config, meta, vars, ts, id);
    }
    void prepare(const pluginhttp::RequestSpec& req, pluginhttp::Headers& out) const {
      out.reserve(req.headers.size());
      std::transform(req.headers.begin(), req.headers.end(), std::back_inserter(out),
                     [&](const auto& h) { return std::make_pair(h.first, substituted(h.second)); });
    }
  } context{mf, *handler, token, config, meta, metadataFile, vars, ts, id.c_str(), renderer, {}, {}, {}, attempts, {}};
  if (attempts.hasDeadline()) context.shouldAbort = [&attempts] { return !attempts.timeAvailable(); };
  const XpPluginOps ops{
      &context, [](void* p, uint32_t operation, uint64_t) -> uint64_t {
        auto& c = *static_cast<DeliveryContext*>(p);
        switch (static_cast<XpPluginDeliveryOp>(operation)) {
          case XP_PLUGIN_DELIVERY_PREPARE:
            c.prepare(c.handler.req, c.headers);
            break;
          case XP_PLUGIN_DELIVERY_DEST:
            c.dest = c.substituted(c.handler.dest);
            break;
          case XP_PLUGIN_DELIVERY_DOWNLOAD: {
            if (!c.attempts.beginAttempt()) return static_cast<uint64_t>(-1);
            const std::string tmp = c.dest + ".part";
            const int status = pluginhttp::requestToFile(nullptr, c.substituted(c.handler.req.url),
                                                         c.handler.req.method, c.substituted(c.handler.req.body),
                                                         c.headers, tmp.c_str(), 1024 * 1024, c.shouldAbort);
            struct InstallContext {
              const std::string& dest;
              const std::string& tmp;
              std::string bak;
            } install{c.dest, tmp, {}};
            const XpPluginOps fileOps{&install, [](void* p, uint32_t operation, uint64_t) -> uint64_t {
                                        auto& c = *static_cast<InstallContext*>(p);
                                        switch (static_cast<XpPluginInstallOp>(operation)) {
                                          case XP_PLUGIN_INSTALL_EXISTS:
                                            return Storage.exists(c.dest.c_str());
                                          case XP_PLUGIN_INSTALL_REMOVE_BACKUP:
                                            if (c.bak.empty()) c.bak = c.dest + ".bak";
                                            Storage.remove(c.bak.c_str());
                                            break;
                                          case XP_PLUGIN_INSTALL_BACKUP:
                                            return Storage.rename(c.dest.c_str(), c.bak.c_str());
                                          case XP_PLUGIN_INSTALL_RENAME:
                                            return Storage.rename(c.tmp.c_str(), c.dest.c_str());
                                          case XP_PLUGIN_INSTALL_RESTORE:
                                            return Storage.rename(c.bak.c_str(), c.dest.c_str());
                                          case XP_PLUGIN_INSTALL_REMOVE_TEMP:
                                            Storage.remove(c.tmp.c_str());
                                            break;
                                          case XP_PLUGIN_INSTALL_COMMIT:
                                            sleepImageChanged(c.dest.c_str());
                                            if (library::isLibraryBookFile(c.dest)) library::markLibraryIndexDirty();
                                            break;
                                          case XP_PLUGIN_INSTALL_RESTORE_ERROR:
                                            LOG_ERR("PEVT", "restore of %s failed", c.dest.c_str());
                                            break;
                                        }
                                        return 0;
                                      }};
            return xp_plugin_install_download(status, &fileOps);
          }
          case XP_PLUGIN_DELIVERY_RESPONSE: {
            if (!c.attempts.beginAttempt()) return static_cast<uint64_t>(-1);
            String body;
            return pluginhttp::request(nullptr, c.substituted(c.handler.req.url), c.handler.req.method,
                                       c.substituted(c.handler.req.body), c.headers, body, MAX_EVENT_RESPONSE, nullptr,
                                       c.shouldAbort);
          }
          case XP_PLUGIN_DELIVERY_RELEASE:
            pluginhttp::Headers{}.swap(c.headers);
            std::string{}.swap(c.dest);
            break;
          case XP_PLUGIN_DELIVERY_REJECTED:
            LOG_ERR("PEVT", "unsafe download dest rejected: %s", c.dest.c_str());
            break;
          case XP_PLUGIN_DELIVERY_MINT: {
            if (!c.attempts.beginAttempt()) return false;
            pluginhttp::Headers authHeaders;
            c.prepare(c.mf.authReq, authHeaders);
            return pluginhttp::mintPasswordToken(nullptr, c.substituted(c.mf.authReq.url), c.mf.authReq.method,
                                                 c.substituted(c.mf.authReq.body), authHeaders, c.mf.authTokenPath,
                                                 c.minted, c.shouldAbort);
          }
          case XP_PLUGIN_DELIVERY_METADATA:
            pluginhttp::loadAllowedFields(c.metadataFile, c.meta, true);
            for (auto& kv : c.meta) kv.first = "{meta." + kv.first + "}";
            break;
          case XP_PLUGIN_DELIVERY_ACCEPT_TOKEN:
            c.token = c.minted;
            std::string{}.swap(c.minted);
            break;
          case XP_PLUGIN_DELIVERY_TOAST: {
            const auto message = c.substituted(c.handler.toast);
            GUI.drawPopup(*c.renderer, message.c_str());
            break;
          }
        }
        return 0;
      }};
  std::string buffer;
  const XpPluginDelivery delivery{&pluginhttp::files, &buffer,           &mf.tokenFile,
                                  span(mf.tokenPath), span(mf.authType), span(mf.authReq.url),
                                  &metadataFile,      &context.dest,     &context.minted};
  return xp_plugin_deliver(&delivery, handler->isDownload(), renderer && !handler->toast.empty(), &ops);
}

}  // namespace

namespace {
void drainFile(const Subscriber& sub, GfxRenderer* renderer, size_t* budget, DrainBudget& attempts) {
  struct Context {
    const Subscriber& sub;
    GfxRenderer* renderer;
    std::string path, raw;
    DrainManifest manifest;
    std::string token, buffer;
    pluginhttp::Headers config;
    DrainBudget& attempts;
  } context{sub, renderer, outboxPath(sub), {}, {}, {}, {}, {}, attempts};
  static const XpPluginDrainFileOps opsCallbacks{
      nullptr,
      [](void* p) { return Storage.exists(static_cast<Context*>(p)->path.c_str()); },
      [](void* p) {
        auto& c = *static_cast<Context*>(p);
        return Storage.readFileToString("PEVT", c.path, MAX_OUTBOX_BYTES + MAX_EVENT_LINE, c.raw);
      },
      [](void* p) {
        auto& c = *static_cast<Context*>(p);
        return loadDrainManifest(c.sub, c.manifest);
      },
      [](void* p) { return static_cast<Context*>(p)->manifest.handlers.size(); },
      [](void* p) { Storage.remove(static_cast<Context*>(p)->path.c_str()); },
      [](void* p, XpPluginInputs* inputs) {
        auto& c = *static_cast<Context*>(p);
        *inputs = {&pluginhttp::files,     &c.buffer, &c.manifest.tokenFile, span(c.manifest.tokenPath),
                   &c.manifest.configFile, &c.token};
      },
      [](void* p) {
        auto& c = *static_cast<Context*>(p);
        pluginhttp::loadAllowedFields(c.manifest.configFile, c.config, false);
        for (auto& kv : c.config) kv.first = "{cfg." + kv.first + "}";
      },
      [](void* p, size_t* budget) {
        const auto& queue = *static_cast<const Context*>(p);
        const XpPluginDrainOps lines{p,
                                     [](void* p, XpPluginSpan line) {
                                       auto& c = *static_cast<Context*>(p);
                                       if (!c.attempts.available()) return false;
                                       return deliverLine(
                                           c.manifest, std::string(reinterpret_cast<const char*>(line.data), line.len),
                                           c.token, c.config, c.renderer, c.attempts);
                                     },
                                     [](void* p) { Storage.remove(static_cast<Context*>(p)->path.c_str()); },
                                     [](void* p, size_t pos) {
                                       const auto& c = *static_cast<const Context*>(p);
                                       return pluginhttp::saveTextFile(c.path.c_str(), c.raw.c_str() + pos);
                                     },
                                     [](void* p, uint32_t event, bool stalled) {
                                       const auto& subscriber = static_cast<Context*>(p)->sub;
                                       switch (static_cast<XpPluginDrainDiagnostic>(event)) {
                                         case XP_PLUGIN_DRAIN_REWRITE:
                                           LOG_ERR("PEVT", "%s: outbox rewrite failed", subscriber.name);
                                           break;
                                         case XP_PLUGIN_DRAIN_FINISHED:
                                           LOG_DBG("PEVT", "%s: drained (stalled=%d)", subscriber.name, stalled);
                                           break;
                                       }
                                     }};
        xp_plugin_drain_lines(span(queue.raw), budget, &lines);
      }};
  auto ops = opsCallbacks;
  ops.ctx = &context;
  xp_plugin_drain_file(budget, &ops, pluginhttp::readToken);
}
}  // namespace
void drain(GfxRenderer* renderer, const size_t maxEvents, const DrainLimits limits) {
  struct Drain {
    GfxRenderer* renderer;
    DrainBudget attempts;
  } state{renderer, {limits.maxAttempts, limits.maxElapsedMs, []() -> uint32_t { return millis(); }}};
  xp_plugin_drain_all(subscribers, maxEvents, &state, [](void* p, const Subscriber* sub, size_t* budget) {
    auto& drain = *static_cast<Drain*>(p);
    if (drain.attempts.available()) drainFile(*sub, drain.renderer, budget, drain.attempts);
  });
}

}  // namespace pluginevents
