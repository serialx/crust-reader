#include "constants.inc"

// Trace each RTC read and clear. Reading the three final values alone would
// miss a changed snapshot order or a clear moved past panic classification.
struct Handoff {
  const char* name;
  uint32_t value;
  operator uint32_t() const {
    trace(name, value);
    return value;
  }
  void operator=(uint32_t v) {
    value = v;
    trace(name, value, 1);
  }
};
Handoff silentRebootMagic{"rtc.magic"}, silentRebootTarget{"rtc.target"}, silentRebootPayload{"rtc.payload"};
uint32_t allowSleepAt;
uint32_t millis() { return 0xffffff00u; }
void registerLogLoopTask() { trace("register.loop"); }
void delay(uint32_t ms) { trace("delay", ms); }
namespace BoardConfig {
struct {
  int wifiMaxTxPower = 12;
  struct {
    int back, power;
  } input;
} ACTIVE;
constexpr int PIN_UNASSIGNED = -1;
void holdPowerRails() { trace("rails"); }
bool isX4Pro() { return scenario.board == 1; }
bool isX4Classic() { return scenario.board == 2; }
bool isPaperMono() { return scenario.board == 3; }
bool isPicco() { return scenario.board == 4; }
bool isEegoA4() { return scenario.board == 5; }
}  // namespace BoardConfig
namespace HalSystem {
void begin() { trace("hal"); }
bool isRebootFromPanic() {
  trace("panic.sample", scenario.panic);
  return scenario.panic;
}
void checkPanic() {
  trace("panic.dump", scenario.panic);
  scenario.panic = false;
}
}  // namespace HalSystem
uint64_t xp_fnv1a64(const uint8_t* data, size_t len) {
  trace("self.fnv", digest(data, len));
  return 0;
}
uint32_t xp_crc32(const uint8_t* data, size_t len) {
  trace("self.crc", digest(data, len));
  return 0;
}
namespace ZipFile {
uint64_t fnvHash64(const char*, size_t) { return 0; }
}  // namespace ZipFile
int mz_crc32(int, const uint8_t*, size_t) { return 0; }
using arduino_event_id_t = int;
using arduino_event_info_t = int;
using esp_err_t = int;
constexpr int ESP_OK = 0, ARDUINO_EVENT_WIFI_STA_START = 1, ARDUINO_EVENT_WIFI_AP_START = 2;
int esp_wifi_set_max_tx_power(int cap) {
  trace("tx.cap", cap);
  return 0;
}
struct {
  void onEvent(void (*)(int, int), int event) { trace("wifi.hook", event); }
} WiFi;
namespace PowerButtonInput {
constexpr int LONG_PRESS_MS = 400;
}
struct HalGPIO {
  enum class WakeupReason { PowerButton, AfterUSBPower, AfterFlash, Other };
  void begin() { trace("gpio", silentRebootMagic.value, silentRebootTarget.value, silentRebootPayload.value); }
  WakeupReason getWakeupReason() {
    trace("wake", scenario.wake);
    return WakeupReason(scenario.wake);
  }
  bool verifyPowerButtonWakeup(int ms) {
    trace("verify", ms, scenario.hold);
    return scenario.hold;
  }
  bool hasTouch() {
    trace("touch", scenario.touch);
    return scenario.touch;
  }
  bool isUsbConnected() {
    trace("usb", scenario.usb);
    return scenario.usb;
  }
  bool isToggleSwitchOn() {
    trace("toggle", scenario.toggle);
    return scenario.toggle;
  }
  bool deviceIsX3() { return scenario.board == 0; }
  void update() { trace("gpio.update"); }
} gpio;
struct Slept {};
struct {
  void begin() { trace("power"); }
  void startDeepSleep(HalGPIO&) {
    trace("sleep");
    throw Slept{};
  }
} powerManager;
struct {
  void begin() { trace("tilt"); }
} halTiltSensor;
struct {
  void begin() { trace("clock"); }
  bool localTime(std::tm& tm) {
    trace("rtc", scenario.rtc);
    tm = {};
    tm.tm_year = 124;
    tm.tm_mday = 1;
    return scenario.rtc;
  }
} halClock;
constexpr const char* SLEEP_FRAME_FILE = "frame";
struct {
  bool begin() {
    trace("sd", scenario.sd);
    return scenario.sd;
  }
  bool exists(const char* file) {
    trace("frame.exists", strcmp(file, SLEEP_FRAME_FILE) == 0, scenario.frame != 0);
    return scenario.frame != 0;
  }
  void prepareForDeepSleep() { trace("sd.sleep"); }
} Storage;
#define FREEINK_MCU_C3 1
#define OMIT_FONTS
constexpr int NOTOSANS_14_FONT_ID = 14, UI_12_FONT_ID = 12, SMALL_FONT_ID = 9;
int fontCacheManager, notosans14FontFamily, ui10FontFamily, ui12FontFamily, smallFontFamily;
void setPanelGrayLevels(uint8_t*) { trace("gray.install"); }
XpAppRuntime appRuntime() {
  trace("runtime");
  return {};
}
#if !CROSSPOINT_VECTOR_FONTS
struct {
  void begin(GfxRenderer&) { trace("fonts.sd"); }
  void applyUiFont(GfxRenderer&, const char*) { trace("fonts.apply"); }
} sdFontSystem;
#endif
#include "display.inc"
bool loadSleepFrameBuffer() {
  trace("frame.load", scenario.frame == 2);
  return scenario.frame == 2;
}
namespace timezones {
void applyToClock() { trace("timezone"); }
}  // namespace timezones
enum class Language : uint8_t {};
struct {
  void setLanguage(Language lang) { trace("locale", int(lang)); }
} I18N;
namespace ButtonNavigator {
void setMappedInputManager(MappedInputManager&) { trace("navigator"); }
}  // namespace ButtonNavigator
namespace pluginevents {
void refreshSubscriptions() { trace("subscriptions"); }
}  // namespace pluginevents
void xp_plugin_refresh(bool) { trace("subscriptions"); }
namespace trustedtime {
void adopt(int64_t seconds) { trace("adopt", seconds); }
void init() { trace("trusted"); }
}  // namespace trustedtime
namespace pageturner {
constexpr int host = 1;
}
namespace bleturner {
void begin(int host, int setting) { trace("ble", host, setting); }
}  // namespace bleturner
bool slideSwitchOwnsLight() {
  trace("slide", scenario.slide);
  return scenario.slide;
}
void applySlideSwitchAtWake() { trace("slide.apply", SETTINGS.doublePwrBtn.value); }
struct {
  void begin(int brightness, int warmth, bool on) { trace("light", brightness, warmth, on); }
  bool present() {
    trace("present", scenario.light);
    return scenario.light;
  }
} Frontlight;
namespace SerialControl {
bool consumeSleepRestart() { return false; }
void beginFrame() { trace("serial.begin"); }
void endFrame() { trace("serial.end"); }
}  // namespace SerialControl
struct {
  void begin(int speed) { trace("serial", speed); }
  void setTxTimeoutMs(int ms) { trace("timeout", ms); }
} Serial, logSerial;

// Independent preprocessing selects both USB branches and the X3 baseline path.
#undef FREEINK_BAND_ONLY
#define FREEINK_BAND_ONLY 0
#define FREEINK_DEVICE_PICCO 0
#define FREEINK_DRIVER_UC8253_X3 1
#define CONFIG_IDF_TARGET_ESP32C3 1
#define ENABLE_SERIAL_LOG
#define CROSSPOINT_WAIT_FOR_USB_SERIAL
#define LOG_SERIAL_HAS_TX_TIMEOUT 1
namespace buffered {
#include "setup.inc"
}
#undef FREEINK_DRIVER_UC8253_X3
#undef FREEINK_DEVICE_PICCO
#undef ENABLE_SERIAL_LOG
#undef ENABLE_SERIAL_CONTROL
#define FREEINK_DEVICE_PICCO 1
namespace picco {
#include "setup.inc"
}
#undef FREEINK_DEVICE_PICCO
#define FREEINK_DEVICE_PICCO 0
#define FREEINK_DEVICE_X4PRO 1
namespace nativeUsb {
#include "setup.inc"
}
#undef FREEINK_DEVICE_X4PRO
#define FREEINK_DEVICE_EEGO_A4 1
namespace eego {
#include "setup.inc"
}
#undef FREEINK_DEVICE_EEGO_A4
#undef FREEINK_BAND_ONLY
#define FREEINK_BAND_ONLY 1

void boot(Scenario s) {
  scenario = s;
  writes = copyNumber = 0;
  silentRebootMagic.value = s.target < 0 ? 0x1234 : 0xc1eab007;
  silentRebootTarget.value = s.target;
  silentRebootPayload.value = s.payload;
  allowSleepAt = 0;
  BoardConfig::ACTIVE.input = s.pins == 2 ? decltype(BoardConfig::ACTIVE.input){-1, -1}
                                          : decltype(BoardConfig::ACTIVE.input){1, s.pins ? 1 : 2};
  APP_STATE.openEpubPath.bytes.assign(s.path ? 96 : 0, 'z');
  APP_STATE.readerActivityLoadCount.value = s.count;
  APP_STATE.lastSleepFromReader.value = s.reader;
  APP_STATE.showBootScreen.value = s.show;
  SETTINGS.language = 0;
  SETTINGS.readerMenuStyle.value = 0;
  SETTINGS.shortPwrBtn.value = s.click ? CrossPointSettings::SLEEP : CrossPointSettings::OTHER;
  SETTINGS.doublePwrBtn.value = CrossPointSettings::PWR_FRONTLIGHT;
  SETTINGS.frontlightRestoreOnWake = s.restore;
  auto run = s.board == 4 ? picco::setup : s.board == 5 ? eego::setup : s.board ? nativeUsb::setup : buffered::setup;
  auto tick = s.board == 4 ? picco::loop : s.board == 5 ? eego::loop : s.board ? nativeUsb::loop : buffered::loop;
  tracking = true;
  try {
    run();
    trace("return", allowSleepAt);
    tick();
  } catch (Slept&) {
    trace("asleep");
  } catch (const std::bad_alloc&) {
    trace("fatal.new", copyNumber);
  }
  tracking = false;
  trace("final", APP_STATE.openEpubPath.bytes.size(), APP_STATE.readerActivityLoadCount.value, writes);
  trace("handoff", silentRebootMagic.value, silentRebootTarget.value, silentRebootPayload.value);
}

void setupCases() {
  start("normal");
  boot({});
  constexpr int upgrades = (1 << Settings) | (1 << Ko) | (1 << Servers);
  for (int failure = 0; failure <= 3; ++failure) {
    start("upgrade", failure);
    Scenario s;
    s.upgrades = upgrades;
    s.failSave = failure;
    s.touch = s.rtc = true;
    s.style = failure % 2 ? 0 : -1;
    s.path = false;
    boot(s);
    // A failed automatic write leaves that old document for the next boot.
    trace("reboot", scenario.upgrades);
    s.upgrades = scenario.upgrades;
    s.failSave = 0;
    boot(s);
  }
  // Tokens expose a resave hook but the current codec never sets it.
  start("token.hook");
  boot({.upgrades = 1 << Tokens});
  for (int id = State; id <= Lcp; ++id) {
    start("missing", id);
    boot({.missing = id});
    start("invalid", id);
    boot({.upgrades = upgrades, .invalid = id, .language = 255});
  }
  for (int target : {-1, 1}) {
    start("sd.error", target);
    boot({.target = target, .panic = true, .recovery = true, .sd = false});
  }
  for (int board = 0; board < 6; ++board) {
    for (int wake = 0; wake < 4; ++wake) {
      for (int bits = 0; bits < 8; ++bits) {
        start("wake", (board * 4 + wake) * 8 + bits);
        Scenario s;
        s.board = board;
        s.wake = wake;
        s.hold = bits & 1;
        s.click = bits & 2;
        s.usb = bits & 4;
        s.panic = s.recovery = true;
        s.show = s.light = s.toggle = bits & 1;
        s.slide = s.restore = bits & 2;
        s.held = s.rtc = bits & 4;
        boot(s);
      }
    }
  }
  start("eego.clean");
  boot({.board = 5, .path = false});
  start("stale.cold");
  boot({.wake = 3, .frame = 2, .show = false, .path = false});
  for (int bits = 0; bits < 16; ++bits) {
    start("silent", bits);
    Scenario s;
    s.target = 2;
    s.payload = bits & 3;
    s.held = bits & 4;
    s.show = bits & 8;
    s.slide = true;
    s.themeWait = 2;
    boot(s);
  }
}

void routeCases() {
  for (int target : {-1, 0, 1, 2, 3, 4, 255}) {
    for (int bits = 0; bits < 8; ++bits) {
      start("priority", (target + 1) * 8 + bits);
      Scenario s;
      s.target = target;
      s.recovery = bits & 1;
      s.panic = bits & 2;
      s.path = bits & 4;
      boot(s);
    }
  }
  for (int pins = 0; pins < 3; ++pins) {
    for (int bits = 0; bits < 16; ++bits) {
      start("guards", pins * 16 + bits);
      Scenario s;
      s.pins = pins;
      s.path = bits & 1;
      s.reader = bits & 2;
      s.back = bits & 4;
      s.count = bits & 8 ? 255 : 0;
      boot(s);
    }
  }
  for (int frame = 0; frame < 3; ++frame) {
    for (int bits = 0; bits < 8; ++bits) {
      start("restore", frame * 8 + bits);
      Scenario s;
      s.frame = frame;
      s.show = false;
      s.path = bits & 1;
      s.band = bits & 2;
      s.board = bits & 4 ? 1 : 0;
      boot(s);
    }
  }
  for (int i = 1; i <= 2; ++i) {
    start("copy.refusal", i);
    boot({.refuse = i});
    start("rearm.failure", i);
    boot({.show = false, .failSave = i});
  }
  start("silent.refusal");
  boot({.target = 1, .refuse = 1});
  start("save.failure");
  boot({.failSave = 1});
  start("home.oom");
  boot({.path = false, .reject = XP_APP_HOME_REQUESTED});
  start("reader.oom");
  boot({.reject = XP_APP_NAVIGATE});
}
