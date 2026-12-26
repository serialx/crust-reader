// Test hardware for the Rust scanner. The host driver owns all paths.
static XpPluginSubscriber observedTable[XP_PLUGIN_MAX_EVENT_PLUGINS]{};
namespace pluginevents {
const XpPluginSubscriber* subscriptionView() { return observedTable; }
}  // namespace pluginevents
extern "C" {
int xp_test_scan(uint8_t, bool, void (*)(XpPluginSpan, XpPluginSpan, bool, bool, bool));
const XpPluginSubscriber* xp_event_table() { return observedTable; }
void xp_native_sd_handle_init(void* p) {
  static_assert(sizeof(HalFile) <= 4 * sizeof(uintptr_t));
  new (p) HalFile;
}
void xp_native_sd_handle_destroy(HalFile* p) { std::destroy_at(p); }
bool xp_web_sd_open(HalFile* p, const char* path) {
  *p = Storage.open(path);
  return bool(*p);
}
bool xp_web_sd_is_dir(HalFile* p) { return p->isDirectory(); }
bool xp_web_sd_next(HalFile* p, HalFile* entry) {
  *entry = p->openNextFile();
  return bool(*entry);
}
size_t xp_web_sd_name(HalFile* p, char* name, size_t cap) { return p->getName(name, cap); }
bool xp_web_sd_exists(const char* path) { return Storage.exists(path); }
XpPluginSpan xp_event_file(void* p, const char* path, size_t limit) {
  static_assert(sizeof(std::string) <= 8 * sizeof(uintptr_t));
  if (!path) {
    std::destroy_at(static_cast<std::string*>(p));
    record("release manifest");
    return {};
  }
  auto& raw = *new (p) std::string;
  if (!Storage.readBoundedFile("PEVT", path, limit, raw)) return {};
  return {reinterpret_cast<const uint8_t*>(raw.data()), raw.size()};
}
void xp_test_subscription(uint32_t event, XpPluginSpan name, XpPluginSpan key, uint8_t value) {
  const auto* plugin = reinterpret_cast<const char*>(name.data);
  const auto* field = reinterpret_cast<const char*>(key.data);
  switch (event) {
    case XP_PLUGIN_SUB_FULL:
      LOG_ERR("PEVT", "subscription table full; ignoring %.*s", int(name.len), plugin);
      break;
    case XP_PLUGIN_SUB_LONG:
      LOG_ERR("PEVT", "plugin name/path too long for events; ignoring %.*s", int(name.len), plugin);
      break;
    case XP_PLUGIN_SUB_UNKNOWN:
      LOG_DBG("PEVT", "%.*s: unknown event '%.*s' ignored", int(name.len), plugin, int(key.len), field);
      break;
    case XP_PLUGIN_SUB_INVALID_META:
      LOG_ERR("PEVT", "%.*s require_meta is not a string; handler ignored", int(key.len), field);
      break;
    case XP_PLUGIN_SUB_ADDED:
      LOG_DBG("PEVT", "%.*s subscribes mask=0x%02x", int(name.len), plugin, unsigned(value));
      break;
    default:
      std::abort();
  }
}
void visit(XpPluginSpan name, XpPluginSpan dir, bool js, bool device, bool manifest) {
  record("%s %.*s %.*s %d%d%d", rawRows ? "raw" : "web", int(name.len), reinterpret_cast<const char*>(name.data),
         int(dir.len), reinterpret_cast<const char*>(dir.data), js, device, manifest);
}
}
