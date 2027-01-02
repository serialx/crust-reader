#pragma once
#include <xp_network_owner.h>

// The shared app calls back with one word on its stack across sleep events
// and state save. Upload and Release instead lend a separate XpSleepUpload.
#if FREEINK_DEVICE_PICCO
extern "C" uint8_t board_charge_poll(bool first);
bool HalPowerManager::holdWhileUsbPowered(HalGPIO&, void (*onStatus)(bool, uint16_t)) const {
  int previous = -1;
  uint16_t percent = 0;
  for (;;) {
    const auto state = board_charge_poll(previous < 0);
    if (state < 2) return state == 1;
    const auto level = getBatteryPercentage();
    if (state != previous || level != percent) onStatus(state == 3, level);
    previous = state;
    percent = level;
  }
}
#endif

namespace {
bool sleepInProgress = false;
struct SleepResources {
  HalPowerManager::Lock power;
  bool radioAllowed;
  bool attempted;
  bool quick;
};
static_assert(sizeof(SleepResources) <= sizeof(uintptr_t));

bool sleepJoin(SleepResources& resources, bool popup) {
  static const XpSleepRadio radio{
      .connected = board_connected,
      .battery = [](uint16_t* out) { return powerManager.readBatteryPercentage(*out); },
      .station = XP_WIFI_PHYSICAL.station_mode,
      .scan = []() -> int16_t {
        XP_WIFI_PHYSICAL.scan_begin();
        const uint32_t start = board_millis();
        while (board_millis() - start < 10000) {
          auto n = XP_WIFI_PHYSICAL.scan_complete();
          if (n != -1) return std::clamp<int32_t>(n, -2, INT16_MAX);
          board_delay(50);
        }
        return -2;
      },
      .ssid = [](int16_t i, char* out) { XP_WIFI_PHYSICAL.scan_ssid(i, out); },
      .rssi = [](int16_t i) { return XP_WIFI_PHYSICAL.scan_rssi(i); },
      .scan_delete = XP_WIFI_PHYSICAL.scan_delete,
      .configure = [] {},
      .disconnect = XP_WIFI_PHYSICAL.disconnect,
      .begin = [](const char* name, const char* key) { XP_WIFI_PHYSICAL.connect(name, key, 1); },
      .millis = board_millis,
      .delay = board_delay,
      .disable_sleep = board_wifi_awake,
      .start_sync = XP_WIFI_PHYSICAL.trusted_time_start,
      .unreadable = [] { LOG_INF("SLP", "Battery level unreadable; joining WiFi anyway"); },
      .low = [](uint16_t level) { LOG_INF("SLP", "Sleep WiFi join skipped: battery %u%% is below 20%%", level); },
      .no_network = [] { LOG_INF("SLP", "Sleep WiFi join skipped: no saved network in range"); },
      .timeout = [] { LOG_INF("SLP", "Join timed out"); },
  };
  return xp_sleep_network_join(&radio, resources.radioAllowed, &resources.attempted, popup);
}
}  // namespace

extern "C" [[noreturn]] void board_park();
extern "C" bool board_retain(bool click, bool splash);
extern "C" bool board_button_wake();

// Resource callbacks in the order requested by xp-ffi/app/driver.rs.
extern "C" bool board_sleep(bool timeout, uintptr_t* slot, uint8_t phase) {
  enum Phase { Begin, Join, BeforeSave, BeforeSync, Finish, Upload, Release };
  switch (phase) {
    case Begin: {
      sleepInProgress = true;
      auto& resources = *new (slot) SleepResources;
      APP_STATE.lastSleepFromReader = activityManager.isReaderActivity();
      xp_hal_time_note(trustedtime::readerServices());
      const bool stopped = bleturner::beforeSleep(2000);
      beginReaderSleepPage();
      resources.radioAllowed = stopped;
      resources.attempted = false;
      resources.quick = false;
      return true;
    }
    case Join:
      return sleepJoin(*std::launder(reinterpret_cast<SleepResources*>(slot)), true);
    case BeforeSave: {
      auto& resources = *std::launder(reinterpret_cast<SleepResources*>(slot));
      resources.quick = SETTINGS.sleepScreen == CrossPointSettings::SLEEP_SCREEN_MODE::QUICK_RESUME ||
                        (timeout && SETTINGS.quickResumeSleepScreen ==
                                        CrossPointSettings::QUICK_RESUME_SLEEP_SCREEN::QUICK_RESUME_AFTER_TIMEOUT);
      APP_STATE.showBootScreen = false;
      return true;
    }
    case BeforeSync: {
      auto& resources = *std::launder(reinterpret_cast<SleepResources*>(slot));
      activityManager.goToSleep(timeout);
      endReaderSleepPage();
      if (!resources.quick && Storage.exists(SLEEP_FRAME_FILE)) Storage.remove(SLEEP_FRAME_FILE);
      if (!syncEngine::sleepSyncPending()) return false;
#if FREEINK_DEVICE_PICCO
      if (gpio.isUsbConnected()) {
        syncEngine::cancelSleepSync();
        return false;
      }
#endif
      if (sleepJoin(resources, false)) return true;
      syncEngine::cancelSleepSync();
      return false;
    }
    case Upload:
      return syncEngine::syncOnSleep(*reinterpret_cast<XpSleepUpload*>(slot));
    case Release:
      syncEngine::releaseSleepUpload(*reinterpret_cast<XpSleepUpload*>(slot));
      return true;
    case Finish:
      if (board_wifi_active()) board_disconnect(true);
#if FREEINK_DEVICE_PICCO
      holdSleepWhileUsbPowered();
#endif
      halTiltSensor.deepSleep();
      display.deepSleep();
      board_park();
    default:
      return false;
  }
}
