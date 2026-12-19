#pragma once

#include <ObfuscationUtils.h>
#include <PersistableStore.h>

namespace lcpdevice {
// One enrolled identity per device, persisted like the other credential
// stores: the private key obfuscated with the device key, the id plain.
class LcpDeviceStore : public PersistableStore<LcpDeviceStore> {
 private:
  LcpDeviceStore() = default;
  friend class PersistableStore<LcpDeviceStore>;

 public:
  std::string deviceId;
  std::string privHex;  // 64 hex chars

  static const char* getFilePath() { return "/.crosspoint/lcp_device.json"; }
  void toJson(const XpStoreJsonOps& doc) const {
    store_bridge::put(doc, store_bridge::rootKey("device_id"), deviceId);
    const String encoded = obfuscation::obfuscateToBase64(privHex);
    store_bridge::putEncoded(doc, store_bridge::rootKey("priv_obf"), privHex.size(), encoded);
  }
  bool fromJson(const XpStoreJsonOps& doc) {
    deviceId = store_bridge::text(doc, store_bridge::rootKey("device_id"));
    bool ok = false;
    bool tooLong = false;
    privHex = obfuscation::deobfuscateFromBase64(store_bridge::text(doc, store_bridge::rootKey("priv_obf")), 64, &ok,
                                                 &tooLong);
    return true;
  }
};
}  // namespace lcpdevice
