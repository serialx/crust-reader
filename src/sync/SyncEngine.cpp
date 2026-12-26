#include "SyncEngine.h"

#include <HalClock.h>
#include <HalStorage.h>
#include <KOReaderCredentialStore.h>
#include <KOReaderSyncClient.h>
#include <Logging.h>
#include <SyncBridge.h>
#include <TrustedTime.h>
#include <esp_mac.h>

#include <algorithm>
#include <ctime>
#include <memory>
#include <new>

static_assert(sizeof(std::string) <= 6 * sizeof(uintptr_t) && alignof(std::string) <= alignof(uint64_t));
static_assert(sizeof(HalFile) <= 12 * sizeof(uintptr_t) && alignof(HalFile) <= alignof(uint64_t));

const XpSyncExchange XP_SYNC_EXCHANGE{
    .http = &XP_EXTENSION_HTTP,
    .exists = [](const char* path) { return Storage.exists(path); },
    .read =
        [](void* slot, const char* module, const char* path, size_t cap) {
          auto& bytes = *new (slot) std::string;
          return Storage.readBoundedFile(module, path, cap, bytes) ? syncSpan(bytes) : XpSyncSpan{};
        },
    .release = [](void* slot) { std::destroy_at(static_cast<std::string*>(slot)); },
    .sidecar =
        [](void* record, const char* module, const char* path, size_t cap) {
          Storage.readBoundedFile(module, path, cap, static_cast<KOReaderProgress*>(record)->metadata->extraJson);
        },
    .mkdir = [](const char* path) { Storage.mkdir(path); },
    .save = [](const char* path, XpSyncSpan data) { return Storage.writeFileAtomic(path, data.data, data.len); },
    .open =
        [](void* slot, const char* path) {
          auto* file = new (slot) HalFile(Storage.open(path));
          if (*file) return true;
          file->~HalFile();
          return false;
        },
    .size = [](void* slot) -> size_t { return static_cast<HalFile*>(slot)->size(); },
    .read_at = [](void* slot, size_t offset, uint8_t* data, size_t len) -> int {
      auto& file = *static_cast<HalFile*>(slot);
      return file.seek(offset) ? file.read(data, len) : -1;
    },
    .close =
        [](void* slot) {
          auto* file = static_cast<HalFile*>(slot);
          file->close();
          file->~HalFile();
        },
    .mac = [](uint8_t* mac) { esp_efuse_mac_get_default(mac); },
    .time = trustedtime::readerServices,
    .clock = [](XpHalClockServices* services) { return halClock.readContext(*services); },
    .age = [] { return halClock.readAgeMs(); },
    .percentage = [](const void* record) { return static_cast<const KOReaderProgress*>(record)->percentage; },
    .set_document =
        [](void* record, const void* hash) {
          static_cast<KOReaderProgress*>(record)->document = *static_cast<const std::string*>(hash);
        },
    .log =
        [](uint8_t event, int result) {
          switch (event) {
            case 0:
              LOG_ERR("SYNC", "Bookmark sync failed");
              break;
            case 1:
              LOG_ERR("SYNC", "Reading session upload failed");
              break;
            case 2:
              LOG_INF("SYNC", "Sync on sleep: progress upload result=%d", result);
              break;
            case 3:
              LOG_ERR("SYNC", "Invalid sync URL");
              break;
            case 4:
            case 5:
              LOG_ERR("SYNC", "HTTP %d (complete=%d)", result, event == 4);
              break;
          }
        },
};

extern "C" bool xp_history_filename() { return KOREADER_STORE.getMatchMethod() != DocumentMatchMethod::BINARY; }
extern "C" int32_t xp_history_zone(int64_t epoch) {
  const auto at = static_cast<time_t>(epoch);
  struct tm local;
  struct tm utc;
  localtime_r(&at, &local);
  gmtime_r(&at, &utc);
  // Reading the UTC fields as local time shifts the result by exactly the zone offset.
  utc.tm_isdst = local.tm_isdst;
  return std::clamp(static_cast<int>((at - mktime(&utc)) / 60), -720, 840);
}

// One atomic append attempt under the HalFile contract. The caller reserves
// a spare leading byte to finish a record interrupted by a power cut.
extern "C" bool xp_history_write(uint8_t* buffer, size_t length) {
  constexpr char LOG_PATH[] = "/.crosspoint/reading_sessions.jsonl";
  auto* line = buffer + 1;
  Storage.mkdir("/.crosspoint");
  HalFile file = Storage.open(LOG_PATH, O_RDWR | O_CREAT | O_APPEND);
  if (!file) {
    LOG_ERR("RSL", "Failed to open the reading session log");
    return false;
  }
  const size_t sizeBefore = file.size();
  // A power cut can leave an unfinished line, which would swallow this record.
  char last = '\n';
  if (sizeBefore && (!file.seek(sizeBefore - 1) || file.read(&last, 1) != 1)) return false;
  if (last != '\n') {
    *--line = '\n';
    ++length;
  }
  const bool written = file.write(line, length) == length;
  // A partial line would swallow the next session appended after it.
  if (!written) file.truncate(sizeBefore);
  file.close();
  if (!written) LOG_ERR("RSL", "Failed to append a reading session");
  return written;
}
