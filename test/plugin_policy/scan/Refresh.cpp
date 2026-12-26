// J5G refresh service for the host callback oracles.
#include <HalStorage.h>
#include <Logging.h>

#include "util/PluginEvents.h"
#include "util/PluginLocations.h"

namespace {
constexpr size_t MAX_MANIFEST_SIZE = 8 * 1024;
XpPluginSpan span(const std::string& s) { return {reinterpret_cast<const uint8_t*>(s.data()), s.size()}; }
}  // namespace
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
}  // namespace
void refreshSubscriptions(const Entries& entries) {
  SubscriptionContext context{entries, {}};
  auto ops = subscriptionOps(context);
  xp_plugin_subscriptions(const_cast<XpPluginSubscriber*>(subscriptionView()), &ops);
}

}  // namespace pluginevents
