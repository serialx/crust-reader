#pragma once

#include <memory>

namespace sleep_test {
using store_test::io;
extern "C" void test_sleep(bool (*)(bool, uintptr_t*, uint8_t), bool);

bool reader, timeout, deepSleepInProgress;
struct HalPowerManager {
  struct Lock {
    Lock() { io.emplace_back("lock"); }
    ~Lock() { io.emplace_back("unlock"); }
  };
  void startDeepSleep(int, bool held) {
    assert(!held);
    io.emplace_back("sleep");
  }
} powerManager;
int gpio;
struct {
  bool isReaderActivity() {
    io.emplace_back("reader");
    return reader;
  }
  void goToSleep(bool timed) {
    assert(timed == timeout && !APP_STATE.showBootScreen);
    io.emplace_back("activity");
  }
} activityManager;
namespace trustedtime {
void note() {
  assert(APP_STATE.lastSleepFromReader == reader && !deepSleepInProgress);
  io.emplace_back("clock");
}
}  // namespace trustedtime
namespace bleturner {
bool beforeSleep(int ms) {
  assert(ms == 2000 && deepSleepInProgress);
  io.emplace_back("ble");
  return true;
}
}  // namespace bleturner
void beginReaderSleepPage() { io.emplace_back("begin"); }
void endReaderSleepPage() { io.emplace_back("end"); }
struct SleepNetwork {
  bool allowed;
  bool attempted = false;
  bool join(bool popup) {
    assert(popup && allowed && !attempted && APP_STATE.showBootScreen);
    attempted = true;
    io.emplace_back("join");
    return true;
  }
};
extern "C" void record_sleep_event() { io.emplace_back("plugins"); }
extern "C" void before_sleep() { io.emplace_back("delivery"); }
bool joinForSleepSync(SleepNetwork& network) {
  assert(network.allowed && network.attempted);
  io.emplace_back("join-sync");
  return reader;
}
extern "C" void prepare_sleep_sync() { io.emplace_back("prepare-sync"); }
struct XpSleepUpload {
  uintptr_t slot;
};
namespace syncEngine {
bool syncOnSleep(XpSleepUpload&) {
  io.emplace_back("sync");
  return reader;
}
void releaseSleepUpload(XpSleepUpload&) { io.emplace_back("release"); }
}  // namespace syncEngine
struct CrossPointSettings {
  enum class SLEEP_SCREEN_MODE { DARK, QUICK_RESUME } sleepScreen;
  enum class QUICK_RESUME_SLEEP_SCREEN { NEVER, QUICK_RESUME_AFTER_TIMEOUT } quickResumeSleepScreen;
} SETTINGS;
void saveSleepFrameBuffer() { io.emplace_back("frame"); }
constexpr int SLEEP_FRAME_FILE = 42;
struct {
  bool exists(int file) {
    assert(file == SLEEP_FRAME_FILE);
    io.emplace_back("exists");
    return true;
  }
  void remove(int file) {
    assert(file == SLEEP_FRAME_FILE);
    io.emplace_back("remove");
  }
  void prepareForDeepSleep() { io.emplace_back("storage"); }
} Storage;
constexpr int WIFI_MODE_NULL = 0, WIFI_OFF = 0;
struct {
  int getMode() const { return 1; }
  void disconnect(bool off) {
    assert(off);
    io.emplace_back("disconnect");
  }
  void mode(int mode) {
    assert(mode == WIFI_OFF);
    io.emplace_back("off");
  }
} WiFi;
struct {
  void deepSleep() { io.emplace_back("tilt"); }
} halTiltSensor;
struct {
  void deepSleep() { io.emplace_back("display"); }
} display;
void drainLogs() { io.emplace_back("drain"); }

#include "sleep.inc"

void check() {
  const auto path = CrossPointState::getFilePath();
  for (bool book : {false, true}) {
    for (bool timed : {false, true}) {
      for (bool quick : {false, true}) {
        for (int failure : {0, 1, 2}) {
          reader = book;
          timeout = timed;
          deepSleepInProgress = false;
          using Mode = CrossPointSettings::SLEEP_SCREEN_MODE;
          SETTINGS.sleepScreen = quick ? Mode::QUICK_RESUME : Mode::DARK;
          SETTINGS.quickResumeSleepScreen = CrossPointSettings::QUICK_RESUME_SLEEP_SCREEN::QUICK_RESUME_AFTER_TIMEOUT;
          APP_STATE.openEpubPath = book ? "/book.epub" : "";
          APP_STATE.lastSleepFromReader = book;
          APP_STATE.showBootScreen = false;
          auto reset = [&] {
            store_test::files[path] = "{}";
            store_test::writes = 0;
            store_test::failWrite = failure == 1;
            String::appendCalls = 0;
            String::failAppendAt = failure == 2 ? 1 : -1;
            io.clear();
          };
          reset();
          assert(APP_STATE.saveToFile() == (failure == 0));
          const auto expected = store_test::files[path];
          const auto writes = store_test::writes;
          std::vector<std::string> trace{"lock", "reader", "clock", "ble", "begin", "plugins", "join", "delivery"};
          trace.insert(trace.end(), io.begin(), io.end());
          trace.insert(trace.end(), {"activity", "end"});
          if (quick || timed)
            trace.emplace_back("frame");
          else
            trace.insert(trace.end(), {"exists", "remove"});
          trace.emplace_back("join-sync");
          if (book) trace.emplace_back("prepare-sync");
          trace.emplace_back("sync");
          if (book) trace.emplace_back("release");
          trace.insert(trace.end(), {"disconnect", "off", "tilt", "display", "storage",
                                     "log:DBG:MAIN:Entering deep sleep", "drain", "sleep", "unlock"});

          reset();
          APP_STATE.lastSleepFromReader = !book;
          APP_STATE.showBootScreen = true;
          test_sleep(enterDeepSleep, timed);
          assert(io == trace && store_test::writes == writes && store_test::files[path] == expected);
          String::failAppendAt = -1;
          store_test::failWrite = false;
          APP_STATE.lastSleepFromReader = !book;
          APP_STATE.showBootScreen = true;
          APP_STATE.openEpubPath = "/reset";
          assert(APP_STATE.loadFromFile());
          assert(APP_STATE.showBootScreen == (failure != 0));
          assert(APP_STATE.lastSleepFromReader == (book && !failure));
          assert(APP_STATE.openEpubPath == (book && !failure ? "/book.epub" : ""));
        }
      }
    }
  }
}
}  // namespace sleep_test
