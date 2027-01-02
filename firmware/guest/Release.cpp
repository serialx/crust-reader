// The update canvas owns the two strings across check and install. The
// shared application parses the response, validates the header and invokes
// progress. The board owns the complete flash transaction.
#include <BoardConfig.h>
#include <Memory.h>

#include "activities/settings/UpdateCanvas.h"

extern "C" {
bool board_station();
bool board_release_begin(size_t);
bool board_release_write(const uint8_t*, size_t);
bool board_release_end(bool);
uint32_t xp_update_partition();
#if !FREEINK_MCU_C3
const uint8_t* board_update_tag();
size_t board_update_tag_length();
#endif
}
namespace {
struct Context {
  std::string& latest;
  std::string& url;
  std::unique_ptr<XpReleaseScratch> parser;
  size_t size = 0;
  bool active = false;
  OtaUpdater::ProgressCallback progress = nullptr;
  void* owner = nullptr;
  ~Context() {
    if (active) board_release_end(false);
  }
};
static_assert(sizeof(Context) <= 7 * sizeof(uintptr_t) && alignof(Context) <= alignof(uintptr_t));
size_t operation(void* raw, XpOtaOperation op, const uint8_t* data, size_t len) {
  auto& c = *static_cast<Context*>(raw);
  switch (op) {
    case XP_OTA_PARSER:
      c.parser = makeUniqueNoThrow<XpReleaseScratch>();
      return reinterpret_cast<size_t>(c.parser.get());
    case XP_OTA_STORE:
      c.latest = c.parser->tag;
      c.url = c.parser->url;
      return 0;
    case XP_OTA_PARTITION:
      return xp_update_partition() >= c.size;
    case XP_OTA_BEGIN:
      c.active = board_release_begin(c.size);
      return !c.active;
    case XP_OTA_WRITE:
      c.active = c.active && board_release_write(data, len);
      return !c.active;
    case XP_OTA_ABORT:
      if (std::exchange(c.active, false)) board_release_end(false);
      return 0;
    case XP_OTA_END:
      return !c.active;
    case XP_OTA_SELECT:
      return !(std::exchange(c.active, false) && board_release_end(true));
    case XP_OTA_CHIP:
      return FREEINK_MCU_C3 ? 5 : FREEINK_MCU_S3 ? 9 : 20;
    case XP_OTA_PROGRESS:
      c.progress(c.owner);
      return 0;
  }
  return 1;
}
// Do not send the server's strings or a signed download URL to the log.
void diagnostic(void*, uint32_t event, size_t bytes, size_t, const char*) {
  switch (event) {
    case 2:
    case 6:
      break;
    case 4:
      LOG_INF("OTA", "No matching asset in latest release");
      break;
    case 5:
      LOG_DBG("OTA", "Found update of %zu bytes", bytes);
      break;
    case 15:
      LOG_INF("OTA", "Update completed");
      break;
    default:
      LOG_ERR("OTA", "Update failed at stage %u", static_cast<unsigned>(event));
  }
}
XpOtaServices services(Context* ctx) {
#if FREEINK_MCU_C3
  static constexpr uint8_t tag[] = "CROSSPOINT-BOARD-V1:x4;";
  return {ctx, operation, nullptr, diagnostic, tag, sizeof(tag) - 1, ctx->progress != nullptr};
#else
  return {ctx, operation, nullptr, diagnostic, board_update_tag(), board_update_tag_length(), ctx->progress != nullptr};
#endif
}
}  // namespace

void OtaUpdater::prepareCheck(void* storage, XpReleaseCheck* job) {
  auto* ctx = new (storage) Context{latestVersion, otaUrl, nullptr};
  *job = {services(ctx), &state, CROSSPOINT_VERSION};
}
void OtaUpdater::prepareInstall(void* storage, XpReleaseInstall* job, ProgressCallback callback, void* owner) {
  auto* ctx = new (storage) Context{latestVersion, otaUrl, nullptr, state.size, false, callback, owner};
  *job = {services(ctx), &state};
}
bool OtaUpdater::isUpdateNewer() const { return state.newer; }
void OtaUpdater::destroy(void* storage) { std::destroy_at(static_cast<Context*>(storage)); }
extern "C" {
void xp_update_station() { board_station(); }
const char* xp_update_ota_url(const void* raw, bool release) {
  return release ? "https://api.github.com/repos/serialx/crust-reader/releases/latest"
                 : static_cast<const Context*>(raw)->url.c_str();
}
}
