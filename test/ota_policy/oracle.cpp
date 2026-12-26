#include "Oracle.h"

#include <iostream>

#include "FirmwareFlasher.h"
#include "OtaBootSwitch.h"
#include "OtaUpdater.h"

#ifdef ORACLE_NATIVE_UPDATE_DRIVER
using ReleaseFixture = OtaUpdater;
#else
#include "HttpDownloader.h"
#include "xp_ui_updates.h"

// The owner now supplies the fetch slot after preparing each native job.
// Use only the scripted transport here, with the production release and asset URLs.
extern "C" const char* xp_update_ota_url(const void*, bool);
static bool fetch(void* owner, bool release, XpOtaSink sink, void* context) {
  return HttpDownloader::fetchUrl(xp_update_ota_url(owner, release),
                                  [=](const uint8_t* data, size_t length) { return sink(context, data, length); });
}

// Drive the same scripted transport through the UI owner. Some engine tests
// deliberately present a confirmation for an older or unchecked release.
struct ReleaseFixture : OtaUpdater {
  ProgressCallback progress = nullptr;
  void* context = nullptr;
  bool locked = false;
  static void lock(void* owner, bool acquire) {
    auto& self = *static_cast<ReleaseFixture*>(owner);
    if (self.locked == acquire) std::abort();
    self.locked = acquire;
  }
  uint32_t checkForUpdate() {
    XpUiUpdateState model{};
    xp_ui_updates_init(&model, XP_UI_UPDATE_OTA, 0);
    XpUiFirmware binding{.activity = this,
                         .mutex = this,
                         .lock = lock,
                         .check =
                             [](void* owner, void* storage, XpReleaseCheck* job) {
                               auto& self = *static_cast<ReleaseFixture*>(owner);
                               if (self.locked) std::abort();
                               self.prepareCheck(storage, job);
                               job->api.fetch = fetch;
                             },
                         .destroy = destroy};
    xp_ui_updates_result(&model, XP_UI_UPDATE_WIFI_RESULT, 1, 0, &binding);
    return binding.result;
  }
  uint32_t installUpdate(ProgressCallback callback = nullptr, void* opaque = nullptr) {
    progress = callback;
    context = opaque;
    XpUiUpdateState model{};
    xp_ui_updates_init(&model, XP_UI_UPDATE_OTA, 0);
    xp_ui_updates_notify(&model, XP_UI_UPDATE_OTA_CHECKED, 0, 1);
    XpUiFirmware binding{.activity = this,
                         .mutex = this,
                         .lock = lock,
                         .install =
                             [](void* owner, void* storage, XpReleaseInstall* job) {
                               auto& self = *static_cast<ReleaseFixture*>(owner);
                               if (self.locked) std::abort();
                               self.prepareInstall(storage, job, self.progress, self.context);
                               job->api.fetch = fetch;
                             },
                         .destroy = destroy};
    xp_ui_updates_result(&model, XP_UI_UPDATE_INSTALL_BEGIN, 0, 0, &binding);
    return binding.result;
  }
};
#endif

namespace firmware_flash {
uint16_t runningPartitionChipId() {
  oracle::record("chip");
  return oracle::fault == "unknown-chip" ? 0xffff : 5;
}
}  // namespace firmware_flash
#ifndef ORACLE_NATIVE_BOOT_SWITCH
namespace ota_boot {
static bool switchTo(const esp_partition_t* dest) {
  if (!dest) return false;
  Context ctx{dest};
  const auto api = services(ctx);
  return xp_ota_boot_switch(&api, dest->subtype);
}
}  // namespace ota_boot
#endif
static void dump(const std::string& name) {
  std::cout << "CASE " << name << '\n';
  for (const auto& line : oracle::trace) std::cout << line << '\n';
}
static void prepare(const std::string& version = "2.1.0-crust.1", bool asset = true) {
  oracle::image.assign(96, 0);
  oracle::image[0] = 0xe9;
  oracle::image[12] = 5;
  oracle::manifest = "{\"tag_name\":\"" + version + "\",\"assets\":[{\"name\":\"crust-" + version +
                     (asset ? "-x3-x4.bin" : "-x4pro.bin") +
                     "\",\"size\":96,\"browser_download_url\":\"https://fw\"}]}";
}
static void install(const std::string& fault, size_t chunk, int cut = -1) {
  oracle::reset();
  prepare();
  oracle::fault = fault;
  oracle::chunk = chunk;
  if (fault == "wrong-chip") oracle::image[12] = 9;
  if (fault == "wrong-board") memcpy(oracle::image.data() + 30, "CROSSPOINT-BOARD-V1:sticky;", 25);
  if (fault == "same-board") memcpy(oracle::image.data() + 30, "CROSSPOINT-BOARD-V1:x4;", 21);
  if (fault == "truncated") oracle::image.resize(13);
  if (fault == "empty") oracle::image.clear();
  if (fault == "zero-size" || fault == "large-size") {
    auto pos = oracle::manifest.find("\"size\":96");
    oracle::manifest.replace(pos, 9, fault == "zero-size" ? "\"size\":0" : "\"size\":1000");
  }
  ReleaseFixture updater;
  auto checked = updater.checkForUpdate();
  oracle::record("checked %d newer %d size %zu", checked, updater.isUpdateNewer(), updater.getOtaSize());
  oracle::step = 0;
  oracle::cut = cut;
  try {
    auto r = updater.installUpdate(
        [](void* p) {
          auto& u = *static_cast<ReleaseFixture*>(p);
          oracle::record("progress %zu %zu", u.getProcessedSize(), u.getTotalSize());
        },
        &updater);
    oracle::record("result %d", r);
  } catch (const std::runtime_error&) {
    oracle::record("power-loss");
  }
  oracle::record("state %zu %d %d", updater.getProcessedSize(), oracle::verified, oracle::selected);
  if (oracle::selected && !oracle::verified) std::abort();
  dump("install-" + fault + "-" + std::to_string(chunk) + "-" + std::to_string(cut));
}
int main(int argc, char** argv) {
  if (argc == 2 && std::string(argv[1]) == "manifests") {
    std::string input;
    int count = 0;
    while (std::getline(std::cin, input)) {
      oracle::reset();
      oracle::manifest = input;
      oracle::chunk = 1 + count % 127;
      ReleaseFixture updater;
      const auto result = updater.checkForUpdate();
      oracle::record("result %d newer %d version %s size %zu", result, updater.isUpdateNewer(),
                     updater.getLatestVersion().c_str(), updater.getOtaSize());
      dump("manifest-" + std::to_string(count++));
    }
    return 0;
  }
  if (argc == 3) {
    int cut = std::stoi(argv[2]);
    if (std::string(argv[1]) == "install-power") {
      install("", 31, cut);
      return 0;
    }
    oracle::reset();
    oracle::otadata.fill(255);
    ota_boot::SelectEntry a{};
    a.ota_seq = 8;
    a.crc = ota_boot::computeSeqCrc(8);
    memcpy(oracle::otadata.data(), &a, 32);
    oracle::cut = cut;
    oraclePartition.subtype = 16;
    oracle::record("result %d", ota_boot::switchTo(&oraclePartition));
    if (memcmp(oracle::otadata.data(), &a, 32)) std::abort();
    dump("boot-power-complete");
    return 0;
  }

  for (const char* v : {"2.1.0-crust.1", "1.2.3-crust.1", "1.2.4-crust.1", "1.2.3", "1.2.4", "1.3.0", "1.1.9", "0.9.9",
                        "1.2.3-rc1", "1.2.3+build", " 2.0.0", "+2.0.0", "-1.2.3", "2", "1.3", "2.0.0rc", "1.6.5rc",
                        "1.5.0-rc-4", "1.2.3-dev-branch-sha"}) {
    oracle::reset();
    prepare(v);
    ReleaseFixture u;
    auto r = u.checkForUpdate();
    oracle::record("manifest %d %d %s %zu %zu", r, u.isUpdateNewer(), u.getLatestVersion().c_str(), u.getOtaSize(),
                   u.getTotalSize());
    dump(std::string("version-") + v);
  }
  for (const char* fault : {"oom", "manifest-fetch", "no-tag", "no-asset"}) {
    oracle::reset();
    prepare("2.1.0-crust.1", std::string(fault) != "no-asset");
    oracle::fault = fault;
    if (oracle::fault == "no-tag") oracle::manifest = "{}";
    ReleaseFixture u;
    auto r = u.checkForUpdate();
    oracle::record("result %d", r);
    dump(std::string("manifest-") + fault);
  }
  for (const char* fault :
       {"", "partition", "begin", "fetch", "write", "verify", "select", "abort", "wrong-chip", "wrong-board",
        "same-board", "unknown-chip", "truncated", "empty", "zero-size", "large-size", "write-after"})
    for (size_t chunk : {1, 7, 13, 14, 31, 96}) install(fault, chunk);
  for (const char* version : {"1.2.3-crust.1", "0.9.0-crust.1"}) {
    oracle::reset();
    prepare(version);
    ReleaseFixture updater;
    updater.checkForUpdate();
    oracle::record("install %d", updater.installUpdate());
    dump(std::string("skip-") + version);
  }
  oracle::reset();
  {
    ReleaseFixture updater;
    oracle::record("install %d", updater.installUpdate());
    dump("skip-unchecked");
  }
  oracle::reset();
  prepare();
  {
    ReleaseFixture updater;
    updater.checkForUpdate();
    oracle::fault = "manifest-fetch";
    oracle::record("check-again %d", updater.checkForUpdate());
    oracle::fault = "";
    oracle::record("retained %d %zu", updater.isUpdateNewer(), updater.getOtaSize());
    oracle::record("install %d", updater.installUpdate());
    dump("retry-null-progress");
  }
  oracle::reset();
  oracle::record("null-boot %d", ota_boot::switchTo(nullptr));
  dump("null-boot");
  for (int variant = 0; variant < 8; ++variant)
    for (const char* fault : {"", "find", "read", "read-second", "erase", "partition-write"}) {
      oracle::reset();
      oracle::fault = fault;
      oracle::otadata.fill(255);
      oracleData.size = variant == 7 ? 4096 : 8192;
      ota_boot::SelectEntry a{};
      a.ota_seq = variant == 6 ? 0xfffffffe : 7;
      a.ota_state = variant == 3 ? 3 : 0;
      a.crc = ota_boot::computeSeqCrc(a.ota_seq);
      if (variant) memcpy(oracle::otadata.data(), &a, 32);
      a.ota_seq = 10;
      a.ota_state = variant == 4 ? 4 : 0;
      a.crc = ota_boot::computeSeqCrc(a.ota_seq) + (variant == 5);
      if (variant > 1 && variant != 6) memcpy(oracle::otadata.data() + 4096, &a, 32);
      oraclePartition.subtype = variant == 5 ? 0 : 17;
      auto result = ota_boot::switchTo(&oraclePartition);
      oracle::record("result %d data %u", result, oracle::hash(oracle::otadata.data(), 8192));
      dump("boot-" + std::to_string(variant) + "-" + fault);
    }
  std::vector<std::string> versions = {
#include "versions.inc"
  };
  for (const auto& current : versions)
    for (const auto& latest : versions) {
      oracle::reset();
      oracle::currentVersion = current;
      prepare(latest);
      ReleaseFixture u;
      u.checkForUpdate();
      std::cout << "VERSION " << current << " | " << latest << " | " << u.isUpdateNewer() << '\n';
    }
}
