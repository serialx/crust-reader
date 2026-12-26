#include <xp_firmware_update.h>
#include <xp_ui_updates.h>

#include <cstdlib>
#include <new>
#include <string>

static size_t otaOperation(void*, XpOtaOperation, const uint8_t*, size_t) { return 0; }
static bool fetch(void*, bool, XpOtaSink, void*) { return false; }
static size_t bootOperation(void*, XpBootOperation, size_t, uint8_t*, size_t) { return 0; }
// The loop cannot drain navigation during a render wait. Queue Back there,
// lose Wi-Fi, then deliver the pending input only after context teardown.
struct Visit {
  XpUiUpdateState model{};
  XpOtaState ota{};
  XpUiInput queued{};
  bool locked = false;
  bool released = false;
};
static size_t parser(void*, XpOtaOperation op, const uint8_t*, size_t) {
  if (op != XP_OTA_PARSER) std::abort();
  static XpReleaseScratch scratch{};
  return reinterpret_cast<size_t>(&scratch);
}
static void disconnectedDuringWait() {
  Visit visit;
  static constexpr uint8_t tag[] = "CROSSPOINT-BOARD-V1:x4;";
  xp_ui_updates_init(&visit.model, XP_UI_UPDATE_OTA, 0);
  XpUiFirmware binding{.activity = &visit,
                       .mutex = &visit,
                       .lock =
                           [](void* owner, bool acquire) {
                             auto& v = *static_cast<Visit*>(owner);
                             if (v.locked == acquire) std::abort();
                             v.locked = acquire;
                           },
                       .check =
                           [](void* owner, void* storage, XpReleaseCheck* job) {
                             auto& v = *static_cast<Visit*>(owner);
                             if (v.locked || !xp_ui_updates_sleep(&v.model)) std::abort();
                             v.queued.pressed = XP_UI_BACK;
                             auto* loan = new (storage) Visit*(&v);
                             *job = {{loan, parser, fetch, nullptr, tag, sizeof(tag) - 1, false}, &v.ota, "1.0.0"};
                           },
                       .destroy =
                           [](void* storage) {
                             auto& v = **static_cast<Visit**>(storage);
                             if (v.locked || v.released) std::abort();
                             v.released = true;
                           }};
  if (xp_ui_updates_result(&visit.model, XP_UI_UPDATE_WIFI_RESULT, 0, 0, &binding) != XP_UI_UPDATE_FINISH ||
      visit.released)
    std::abort();
  xp_ui_updates_result(&visit.model, XP_UI_UPDATE_WIFI_RESULT, 1, 0, &binding);
  if (binding.result != 2 || !visit.released || visit.locked) std::abort();
  xp_ui_updates_notify(&visit.model, XP_UI_UPDATE_OTA_CHECKED, binding.result, 0);
  XpUiUpdateFeedback feedback{};
  if (xp_ui_updates_input(&visit.model, &visit.queued, &feedback, 1, 0, 0).action != XP_UI_UPDATE_FINISH) std::abort();
}
static void checkBoards() {
  for (const std::string board : {"x4pro", "x4c", "metalio_eink4", "x4", "papermono", "sticky", "ws397", "m5paper",
                                  "eego_a4", "picco", "murphy_m4", "lilygo", "m5", "murphy", "delink", "onepage"}) {
    const auto tag = "CROSSPOINT-BOARD-V1:" + board + ";";
    struct Response {
      XpReleaseScratch scratch{};
      std::string body, events;
      size_t split;
    } response;
    response.body = R"({"tag_name":"2.1.0-crust.1","assets":[{"name":"other.bin"},{"name":"crust-2.1.0-crust.1-)" +
                    (board == "x4" ? "x3-x4" : board) +
                    R"(.bin","size":42,"browser_download_url":"文\u00e9"}],"tag_name":"2.1.0-crust.2"})";
    XpOtaServices ops{&response,
                      [](void* ctx, XpOtaOperation op, const uint8_t*, size_t) -> size_t {
                        auto& r = *static_cast<Response*>(ctx);
                        if (op == XP_OTA_PARSER) return reinterpret_cast<size_t>(&r.scratch);
                        if (op != XP_OTA_STORE) std::abort();
                        r.events += "S";
                        return 0;
                      },
                      [](void* ctx, bool release, XpOtaSink sink, void* user) {
                        auto& r = *static_cast<Response*>(ctx);
                        auto* bytes = reinterpret_cast<const uint8_t*>(r.body.data());
                        return release && sink(user, bytes, r.split) &&
                               sink(user, bytes + r.split, r.body.size() - r.split);
                      },
                      [](void* ctx, uint32_t event, size_t, size_t, const char*) {
                        static_cast<Response*>(ctx)->events += std::to_string(event);
                      },
                      reinterpret_cast<const uint8_t*>(tag.data()),
                      tag.size(),
                      false};
    for (response.split = 0; response.split <= response.body.size(); ++response.split) {
      response.scratch = {};
      response.events.clear();
      XpOtaState state{};
      if (xp_ota_check(&state, &ops, "2.1.0-crust.1") || !state.newer || state.size != 42 ||
          response.events != "2S56" || std::string(response.scratch.tag) != "2.1.0-crust.2" ||
          std::string(response.scratch.url) != "文é")
        std::abort();
    }
  }
}
int main() {
  checkBoards();
  disconnectedDuringWait();
  XpOtaState state{};
  constexpr uint8_t tag[] = "CROSSPOINT-BOARD-V1:x4;";
  const XpOtaServices ota{nullptr, otaOperation, fetch, nullptr, tag, sizeof(tag) - 1, false};
  if (xp_ota_check(&state, &ota, "1.0.0") != 6) return 1;
  state.newer = true;
  if (xp_ota_install(&state, &ota) != 5) return 2;
  state.newer = false;
  if (xp_ota_install(&state, &ota) != 4) return 3;
  const XpBootServices boot{nullptr, bootOperation, nullptr};
  if (xp_ota_boot_switch(&boot, 16)) return 4;
}
