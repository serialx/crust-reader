// test_preview_wake.py inserts the product switch helpers and the actual
// guest call sites. No scheduler or device is needed to exercise the policy.
#include <cassert>

struct CrossPointSettings {
  enum SLIDE_SWITCH_ACTION { SLIDE_SWITCH_FRONTLIGHT, SLIDE_SWITCH_NIGHT_MODE, SLIDE_SWITCH_TOUCH_CONTROLS };
  enum { TOUCH_READER_OFF, TOUCH_READER_ON, PWR_FRONTLIGHT, IGNORE };
  SLIDE_SWITCH_ACTION slideSwitchAction = SLIDE_SWITCH_FRONTLIGHT;
  int frontlightBrightness = 45, frontlightWarmth = 37, doublePwrBtn = PWR_FRONTLIGHT;
  int frontlightOn = 1, frontlightRestoreOnWake = 0, screenInverted = 0, touchReaderControls = TOUCH_READER_OFF;
  int writes = 0;
  void saveToFile() { ++writes; }
} SETTINGS;
struct {
  bool fitted = true, lit = false;
  void begin(int brightness, int warmth, bool on) {
    assert(brightness == 45 && warmth == 37);
    lit = fitted && on;
  }
  bool present() { return fitted; }
  bool isOn() { return lit; }
  void setOn(bool on) { lit = on; }
} Frontlight;
struct {
  bool fitted = false, on = false;
  bool hasToggleSwitch() { return fitted; }
  bool isToggleSwitchOn() { return on; }
} gpio;
// SWITCH
// POLICY

void bind(int networkBoot) {
  constexpr int LightOn = 8;
  // BIND
}

namespace BoardConfig {
constexpr int PIN_UNASSIGNED = -1;
struct {
  struct {
    int back = 0, power = 0;
  } input;
} ACTIVE;
bool isEegoA4() { return FREEINK_DEVICE_EEGO_A4; }
}  // namespace BoardConfig
struct MappedInputManager {
  enum class Button { Back };
  bool down = true;
  bool isPressed(Button) { return down; }
} mappedInputManager;
struct {
  bool showBootScreen;
  void saveToFile() {}
} APP_STATE;
struct {
  bool exists(int) { return true; }
} Storage;
constexpr int SLEEP_FRAME_FILE = 0;
bool loadSleepFrameBuffer() { return true; }
struct {
  bool splash = false;
  void goToBoot() { splash = true; }
} activityManager;

bool home(bool networkBoot, bool retainScreen, bool expectedClean) {
  // SPLASH
  assert(cleanHome == expectedClean);
  return /* HOME */;
}

int main() {
  // src/main.cpp:1053-1071. Restore on ordinary wake only if enabled.
  bind(0);
  assert(!Frontlight.lit && SETTINGS.frontlightOn && SETTINGS.writes == 0);
  SETTINGS.frontlightRestoreOnWake = 1;
  bind(0);
  assert(Frontlight.lit);
  bind(1);
  assert(!Frontlight.lit);
  SETTINGS.frontlightOn = 0;
  bind(9);
  assert(Frontlight.lit && !SETTINGS.frontlightOn);
  Frontlight.fitted = false;
  bind(0);
  assert(!Frontlight.lit && SETTINGS.doublePwrBtn == CrossPointSettings::IGNORE);

  // src/main.cpp:184-203. The Picco switch owns just its selected setting.
  Frontlight.fitted = true;
  gpio.fitted = gpio.on = true;
  bind(0);
  assert(Frontlight.lit && SETTINGS.frontlightOn && SETTINGS.writes == 1);
  bind(0);
  assert(SETTINGS.writes == 1);
  SETTINGS.slideSwitchAction = CrossPointSettings::SLIDE_SWITCH_NIGHT_MODE;
  bind(0);
  assert(SETTINGS.screenInverted && SETTINGS.writes == 2);
  SETTINGS.slideSwitchAction = CrossPointSettings::SLIDE_SWITCH_TOUCH_CONTROLS;
  bind(0);
  assert(SETTINGS.touchReaderControls && SETTINGS.writes == 3);
  gpio.on = false;
  bind(0);
  assert(!SETTINGS.touchReaderControls && SETTINGS.screenInverted && SETTINGS.writes == 4);

  // src/main.cpp:1113-1124,1147-1154. A shared Power/Back key must not
  // divert the wake to Home. A separate held Back key still does.
  assert(!home(false, false, FREEINK_DEVICE_EEGO_A4) && activityManager.splash);
  activityManager.splash = false;
  BoardConfig::ACTIVE.input.power = 3;
  assert(home(false, true, false) && !activityManager.splash);
  mappedInputManager.down = false;
  assert(!home(true, false, false) && !activityManager.splash);
}
