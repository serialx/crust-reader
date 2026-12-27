#include <HalStorage.h>

#include <algorithm>

#include "CrossPointSettings.h"
#include "util/PluginLocations.h"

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
}  // namespace PluginLocations
