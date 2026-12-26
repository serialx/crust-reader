namespace PluginLocations {
namespace {
struct Scan {
  explicit Scan(const char* const* paths) : roots(paths) {}
  const char* const* roots;
  std::vector<Entry> entries;
  HalFile root, entry;
  XpPluginLocationOps api() {
    return {this,
            [](void* p, size_t r) {
              auto& c = *static_cast<Scan*>(p);
              c.entry = HalFile{};
              c.root = HalFile{};
              c.root = Storage.open(c.roots[r]);
              return c.root && c.root.isDirectory();
            },
            [](void* p) {
              auto& c = *static_cast<Scan*>(p);
              c.entry = c.root.openNextFile();
              return static_cast<bool>(c.entry);
            },
            [](void* p) { return static_cast<Scan*>(p)->entry.isDirectory(); },
            [](void* p, char* name, size_t capacity) -> size_t {
              auto& entry = static_cast<Scan*>(p)->entry;
              return entry.getName(name, capacity) ? strnlen(name, capacity) : 0;
            },
            [](void*, const char* path) { return Storage.exists(path); },
            [](void* p, XpPluginSpan name, XpPluginSpan dir, bool js, bool device, bool manifest) {
              auto& entries = static_cast<Scan*>(p)->entries;
              entries.push_back({{reinterpret_cast<const char*>(name.data), name.len},
                                 {reinterpret_cast<const char*>(dir.data), dir.len},
                                 js,
                                 device,
                                 manifest});
            }};
  }
};
}  // namespace
void beginScan(void* storage, const char* const* roots, XpPluginLocationOps* ops) {
  static_assert(sizeof(Scan) <= 96 * sizeof(uintptr_t) && alignof(Scan) <= alignof(uintptr_t));
  auto* scan = new (storage) Scan(roots);
  if (!roots) return;
  scan->entries.reserve(8);
  *ops = scan->api();
}

size_t finishScan(void* storage) {
  auto& scan = *static_cast<Scan*>(storage);
  auto entries = std::move(scan.entries);
  scan.~Scan();
  return (new (storage) std::vector<Entry>(std::move(entries)))->size();
}

bool samplePlugin(void* storage, size_t i, bool* js, bool* device, bool* manifest) {
  const auto& entry = (*static_cast<std::vector<Entry>*>(storage))[i];
  *js = entry.hasPluginJs;
  *device = entry.hasDevice;
  *manifest = entry.hasManifest;
  return isPluginQuarantined(entry.dir);
}

void keepPlugin(void* storage, size_t to, size_t from) {
  auto& entries = *static_cast<std::vector<Entry>*>(storage);
  entries[to] = std::move(entries[from]);
}

std::vector<Entry> scanPluginsOnDisk() {
  Scan scan(ROOTS);
  scan.entries.reserve(8);
  const auto ops = scan.api();
  xp_plugin_scan(&ops, false);
  return std::move(scan.entries);
}
std::vector<Entry> scanPlugins() {
  if (!SETTINGS.pluginsEnabled) return {};
  auto plugins = scanPluginsOnDisk();
  plugins.erase(std::remove_if(plugins.begin(), plugins.end(),
                               [](const Entry& e) {
                                 return !isDiscoverableEntry(isPluginQuarantined(e.dir), e.hasPluginJs, e.hasDevice,
                                                             e.hasManifest);
                               }),
                plugins.end());
  return plugins;
}
bool isPluginQuarantined(const std::string& dir) { return Storage.exists((dir + "/" + INSTALL_MARKER).c_str()); }
}
namespace {

XpPluginSpan span(const std::string& s) { return {reinterpret_cast<const uint8_t*>(s.data()), s.size()}; }
XpPluginSpan span(const char* s) { return {reinterpret_cast<const uint8_t*>(s), s ? strlen(s) : 0}; }
constexpr const char* OUTBOX_NAME = "/events.jsonl";
constexpr size_t MAX_MANIFEST_SIZE = 8 * 1024;

// Static subscription table: one slot per installed plugin that declares an
// "events" section. Rebuilt by refreshSubscriptions(); sized for a full
// plugin list screen, not a marketplace.
constexpr size_t MAX_EVENT_PLUGINS = XP_PLUGIN_MAX_EVENT_PLUGINS;
using Subscriber = XpPluginSubscriber;
static_assert(static_cast<size_t>(pluginevents::Event::COUNT) == XP_PLUGIN_EVENT_COUNT);
Subscriber subscribers[MAX_EVENT_PLUGINS]{};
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

}
namespace web {
XpWebText span(const std::string& value) { return {reinterpret_cast<const uint8_t*>(value.data()), value.size()}; }
struct PluginScanStorage {
  using Entries = std::vector<PluginLocations::Entry>;
  uintptr_t storage[96];
  bool ready = false;
  std::string scratch;
  Entries& entries() { return *std::launder(reinterpret_cast<Entries*>(storage)); }
  ~PluginScanStorage() {
    if (ready) entries().~Entries();
  }
};
PluginScanStorage& plugins(void* p) { return *static_cast<PluginScanStorage*>(p); }

extern "C" {
bool xp_web_plugins_enabled() { return SETTINGS.pluginsEnabled; }
void* xp_web_plugins_new() { return new (std::nothrow) PluginScanStorage; }
void xp_web_plugins_delete(void* p) { delete static_cast<PluginScanStorage*>(p); }
void xp_web_scan_begin(void* p, const char* const* roots, XpPluginLocationOps* ops) {
  PluginLocations::beginScan(plugins(p).storage, roots, ops);
}
size_t xp_web_scan_finish(void* p) {
  auto& b = plugins(p);
  const size_t count = PluginLocations::finishScan(b.storage);
  b.ready = true;
  return count;
}
bool xp_web_scan_sample(void* p, size_t i, XpWebPluginEntry* out) {
  auto& b = plugins(p);
  const auto& entry = b.entries()[i];
  out->name = span(entry.name);
  out->dir = span(entry.dir);
  return PluginLocations::samplePlugin(b.storage, i, &out->js, &out->device, &out->manifest);
}
void xp_web_scan_keep(void* p, size_t to, size_t from) { PluginLocations::keepPlugin(plugins(p).storage, to, from); }

}}
extern "C" {
void xp_settings_plugins_begin(void* storage, const char* const* roots, XpPluginLocationOps* ops) {
  PluginLocations::beginScan(storage, roots, ops);
}
void xp_settings_plugins_end(void* storage) {
  PluginLocations::finishScan(storage);
  std::destroy_at(static_cast<std::vector<PluginLocations::Entry>*>(storage));
}


size_t xp_settings_finish_scan(void* storage) { return PluginLocations::finishScan(storage); }
bool xp_settings_plugin(void* storage, size_t i, bool* js, bool* device, bool* manifest) {
  return PluginLocations::samplePlugin(storage, i, js, device, manifest);
}
void xp_settings_keep(void* storage, size_t to, size_t from) { PluginLocations::keepPlugin(storage, to, from); }
XpPluginSubscriber* xp_settings_subscriptions(void* storage, size_t count, XpPluginSubscriptionOps* ops) {
  return pluginevents::prepareSubscriptions(storage, count, ops);
}
void xp_settings_release_plugins(void* storage) { pluginevents::releaseSubscriptions(storage); }
}
