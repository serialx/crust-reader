#pragma once

#include <xp_firmware_update.h>

#include <string>

class OtaUpdater {
  XpOtaState state{};
  std::string latestVersion;
  std::string otaUrl;

 public:
  using ProgressCallback = void (*)(void* ctx);

  enum OtaUpdaterError {
    OK = 0,
    NO_UPDATE,
    HTTP_ERROR,
    JSON_PARSE_ERROR,
    UPDATE_OLDER_ERROR,
    INTERNAL_UPDATE_ERROR,
    OOM_ERROR,
    WRONG_DEVICE_ERROR,
  };

#ifndef ARDUINO
  size_t getOtaSize() const { return state.size; }  // Host OTA oracle
#endif

  size_t getProcessedSize() const { return state.processed; }

  size_t getTotalSize() const { return state.total; }

  OtaUpdater() = default;
  bool isUpdateNewer() const;
  const std::string& getLatestVersion() const;
  void prepareCheck(void* storage, XpReleaseCheck* job);
  void prepareInstall(void* storage, XpReleaseInstall* job, ProgressCallback progress, void* opaque);
  static void destroy(void* storage);
};
