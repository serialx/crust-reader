#include <xp_firmware_update.h>
#include <xp_ui_updates.h>

#include <cstdlib>
#include <new>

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
  if (op != XP_OTA_PARSER && op != XP_OTA_ASSET) std::abort();
  return 1;
}
static void disconnectedDuringWait() {
  Visit visit;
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
                             *job = {{loan, parser, fetch, nullptr, nullptr, 0, false}, &v.ota, "1.0.0"};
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
int main() {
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
