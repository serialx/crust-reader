#include <BoardConfig.h>
#include <HalClock.h>
#include <HalFrontlight.h>
#include <HalGPIO.h>
#include <HalPowerManager.h>
#include <HalSystem.h>
#include <HalTiltSensor.h>
#ifdef ENABLE_SERIAL_CONTROL
#include <SerialInput.h>
#endif

HalGPIO gpio;
HalPowerManager powerManager;
HalClock halClock;
HalTiltSensor halTiltSensor;
namespace {
struct Frame {
  uint8_t down, pressed, released;
  uint32_t held, power;
};
Frame frame;
#if FREEINK_MCU_S3
struct Contact {
  uint32_t flags, held;
  float start[2], end[2];
  bool position(unsigned mask, float& x, float& y, bool latest = false) const {
    if (!(flags & mask)) return false;
    const auto* p = latest ? end : start;
    x = p[0];
    y = p[1];
    return true;
  }
};
Contact contact;
extern "C" void board_touch(Contact*, bool);
extern "C" void board_shared_power(bool);
#endif
#ifdef ENABLE_SERIAL_CONTROL
bool physicalActive;
#endif
void event(void*, uint32_t, uint32_t, uint32_t, uint32_t, uint32_t) {}
}  // namespace
extern "C" uint32_t board_sample(Frame*, bool);
extern "C" int32_t board_battery();
extern "C" bool board_usb();
enum class Model : uint8_t { X3, X3Uc8279, Ssd1677, Uc8179, Uc8279 };
struct Identity {
  Model model;
  uint8_t variant;
};
extern "C" Identity board_identity();
extern "C" bool board_calendar(XpHalCalendar*);

void HalGPIO::begin() {
#if FREEINK_MCU_C3
  const auto id = board_identity();
  _deviceType = (id.model == Model::X3 || id.model == Model::X3Uc8279) ? DeviceType::X3 : DeviceType::X4;
  BoardConfig::ACTIVE = deviceIsX3() ? BoardConfig::XTEINK_X3 : BoardConfig::XTEINK_X4;
  switch (id.model) {
    case Model::X3Uc8279:
      BoardConfig::ACTIVE = BoardConfig::XTEINK_X3_UC8279;
      break;
    case Model::X3:
    case Model::Ssd1677:
      break;
    case Model::Uc8179:
      BoardConfig::ACTIVE.displayController = BoardConfig::DisplayController::UC8179;
      break;
    case Model::Uc8279:
      BoardConfig::ACTIVE.displayController = BoardConfig::DisplayController::UC8279;
      break;
  }
  BoardConfig::ACTIVE.displayControllerVariant = id.variant;
#endif
  update();
}
void HalGPIO::update() {
  auto input = pollRaw();
  xp_hal_input_update(input.state, input.buttons, input.usb);
}
XpHalInputPoll HalGPIO::pollRaw() {
  board_sample(&frame, true);
#if FREEINK_MCU_S3
  board_touch(&contact, false);
#endif
#ifdef ENABLE_SERIAL_CONTROL
  physicalActive = frame.down || frame.pressed || frame.released;
  if (serialInput.down() || serialInput.released()) frame.held = serialInput.heldMs(board_millis());
  if ((serialInput.down() | serialInput.released()) & (1 << BTN_POWER)) frame.power = frame.held;
  frame.down |= serialInput.down();
  frame.pressed |= serialInput.pressed();
  frame.released |= serialInput.released();
#endif
  return {&state, 0, isUsbConnected()};
}
#ifdef ENABLE_SERIAL_CONTROL
bool HalGPIO::physicalInputActive() const { return physicalActive; }
#endif
XpHalRawInput HalGPIO::rawInputSample() {
  if (board_power_pressed()) return {1, 0, 0, 0};
  Frame discard;
  const auto v = board_sample(&discard, false);
#if FREEINK_MCU_C3
  return {0, 0, int(v & 65535), int(v >> 16)};
#else
  return {0, static_cast<uint8_t>(v & 255), 4095, 4095};
#endif
}
bool HalGPIO::rawInputActive() {
  auto s = rawInputSample();
  return s.power || s.auxiliary || xp_hal_input_adc(s.first, s.second);
}
bool HalGPIO::isPressed(uint8_t i) const { return i <= BTN_POWER && (frame.down & (1 << i)); }
bool HalGPIO::wasPressed(uint8_t i) const { return i <= BTN_POWER && (frame.pressed & (1 << i)); }
bool HalGPIO::wasReleased(uint8_t i) const { return i <= BTN_POWER && (frame.released & (1 << i)); }
bool HalGPIO::wasAnyPressed() const { return frame.pressed; }
bool HalGPIO::wasAnyReleased() const { return frame.released; }
unsigned long HalGPIO::getHeldTime() const { return frame.held; }
unsigned long HalGPIO::getPowerButtonHeldTime() const { return frame.power; }
bool HalGPIO::isUsbConnected() const { return board_usb(); }
bool HalGPIO::wasUsbStateChanged() const { return state.usb_changed; }
#if FREEINK_MCU_C3
bool HalGPIO::isXteinkDevice() const { return true; }
bool HalGPIO::hasEdgeSideButtons() const { return deviceIsX3(); }
#else
bool HalGPIO::isXteinkDevice() const { return false; }
bool HalGPIO::hasEdgeSideButtons() const {
  return deviceIsX3() || BoardConfig::isX4Pro() || BoardConfig::isX4Classic();
}
#endif
#if FREEINK_MCU_S3
bool HalGPIO::hasToggleSwitch() const { return BoardConfig::ACTIVE.input.toggleSwitch >= 0; }
bool HalGPIO::isToggleSwitchOn() const { return contact.flags & 2048; }
bool HalGPIO::hasHomeKey() const { return BoardConfig::hasHomeKey(); }
bool HalGPIO::wasHomeKeyPressed() const { return contact.flags & 64; }
bool HalGPIO::wasHomeKeyTapped() const { return contact.flags & 128; }
bool HalGPIO::wasHomeKeyLongPressed() const { return contact.flags & 256; }
bool HalGPIO::hasTouch() const { return contact.flags & 1024; }
bool HalGPIO::wasTouchDown(float& x, float& y) const { return contact.position(1, x, y); }
bool HalGPIO::wasTouchTap(float& x, float& y) const { return contact.position(2, x, y); }
bool HalGPIO::wasTouchLongPress(float& x, float& y) const { return contact.position(4, x, y); }
bool HalGPIO::isTouchTapCandidate(float& x, float& y, unsigned long& ms) const {
  if (!contact.position(512, x, y)) return false;
  ms = contact.held;
  return true;
}
bool HalGPIO::isTouchHeldAt(float& x, float& y) const { return contact.position(8, x, y, true); }
bool HalGPIO::wasSwipe(float& x, float& y, float& x2, float& y2) const {
  return contact.position(16, x, y) && contact.position(16, x2, y2, true);
}
bool HalGPIO::wasTouchActivity() const {
  // InputManager.cpp:903-910. Holding still does not restart the idle timer.
  return (contact.flags & (1 | 32)) || (!(contact.flags & 8) && (contact.flags & (64 | 128 | 256)));
}
bool HalGPIO::wasTouchReleased() const { return contact.flags & 32; }
unsigned long HalGPIO::lastTouchHeldMs() const { return contact.held; }
void HalGPIO::suppressTouchContact() { board_touch(&contact, true); }
void HalGPIO::setSharedConfirmPowerShortPressEmitsPower(bool enabled) { board_shared_power(enabled); }
#else
bool HalGPIO::hasToggleSwitch() const { return false; }
bool HalGPIO::isToggleSwitchOn() const { return false; }
bool HalGPIO::hasHomeKey() const { return false; }
bool HalGPIO::wasHomeKeyPressed() const { return false; }
bool HalGPIO::wasHomeKeyTapped() const { return false; }
bool HalGPIO::wasHomeKeyLongPressed() const { return false; }
bool HalGPIO::hasTouch() const { return false; }
bool HalGPIO::wasTouchDown(float&, float&) const { return false; }
bool HalGPIO::wasTouchTap(float&, float&) const { return false; }
bool HalGPIO::wasTouchLongPress(float&, float&) const { return false; }
bool HalGPIO::isTouchTapCandidate(float&, float&, unsigned long&) const { return false; }
bool HalGPIO::isTouchHeldAt(float&, float&) const { return false; }
bool HalGPIO::wasSwipe(float&, float&, float&, float&) const { return false; }
bool HalGPIO::wasTouchActivity() const { return false; }
bool HalGPIO::wasTouchReleased() const { return false; }
unsigned long HalGPIO::lastTouchHeldMs() const { return 0; }
void HalGPIO::suppressTouchContact() {}
void HalGPIO::setSharedConfirmPowerShortPressEmitsPower(bool) {}

#endif

HalFrontlight HalFrontlight::instance;
#if FREEINK_MCU_C3
void HalFrontlight::begin(uint8_t, uint8_t, bool) {
  // Neither Xteink board has a frontlight to probe.
  assert(!present());
}
#else
void HalFrontlight::begin(uint8_t brightness, uint8_t warmth, bool on) {
  available = board_light(0, 0, 0);
  if (!available) return;
  xp_hal_light_brightness(&state, brightness);
  xp_hal_light_on(&state, on);
  writeOutput(xp_hal_light_output(&state));
  writeWarmth(xp_hal_percent(warmth));
}
void HalFrontlight::setBrightness(uint8_t percent) {
  if (xp_hal_light_brightness(&state, percent)) writeOutput(state.brightness);
}
void HalFrontlight::setWarmth(uint8_t percent) { writeWarmth(xp_hal_percent(percent)); }
void HalFrontlight::setOn(bool on) {
  if (xp_hal_light_on(&state, on)) writeOutput(xp_hal_light_output(&state));
}
#endif

HalPowerManager::Lock::Lock() {
  const auto ops = powerManager.services();
  valid = xp_hal_power_lock(&powerManager.state, &ops);
}
HalPowerManager::Lock::~Lock() {
  const auto ops = powerManager.services();
  xp_hal_power_unlock(&powerManager.state, &ops, valid);
}
void HalPowerManager::begin() {
  static BoardLock idle;
  modeMutex = board_lock_init(&idle);
  state.normal_freq = 160;
}
XpHalPowerServices HalPowerManager::services() {
  // The app tracks idle transitions even when both frequencies are the
  // same. esp-rtos waits for interrupts between deadlines.
  return {modeMutex,
          [](void* raw, XpHalPowerOp op, int32_t requested) -> int32_t {
            auto* lock = static_cast<BoardLock*>(raw);
            switch (op) {
              case XP_HAL_POWER_WIFI:
                return board_wifi_active();
              case XP_HAL_POWER_LOCK:
                return board_lock_take(lock, UINT32_MAX);
              case XP_HAL_POWER_UNLOCK:
                board_lock_give(lock);
                return 0;
              case XP_HAL_POWER_FREQUENCY:
                return requested == 160;
            }
            return 0;
          },
          [](void*, uint32_t transition, uint32_t, uint32_t, uint32_t, uint32_t) {
            if (transition == 0) LOG_DBG("PWR", "Going to low-power mode (WFI)");
          },
          state.normal_freq};
}
XpHalBattery* HalPowerManager::batteryContext(XpHalBatteryServices& s, bool& gauge) const {
  gauge = gpio.deviceIsX3() || (FREEINK_MCU_S3 && !BoardConfig::isPicco());
  s = {nullptr, board_millis,
       [](void*, uint16_t* out) {
         auto percent = board_battery();
         if (percent < 0 || percent > 100) return false;
         *out = percent;
         return true;
       },
       [](void*) -> uint16_t { return std::max<int32_t>(0, board_battery()); }};
  return &batteryState;
}
uint16_t HalPowerManager::getBatteryPercentage() const {
  XpHalBatteryServices s;
  bool gauge;
  batteryContext(s, gauge);
  return xp_hal_power_battery(&batteryState, &s, gauge);
}
bool HalPowerManager::readBatteryPercentage(uint16_t& out) const {
  const auto value = board_battery();
  if (value < 0) return false;
  out = value;
  return true;
}
bool HalPowerManager::cachedGaugePercentage(uint16_t& out) const {
  return (gpio.deviceIsX3() || (FREEINK_MCU_S3 && !BoardConfig::isPicco())) &&
         xp_hal_power_cached_gauge(&batteryState, board_millis(), &out);
}

void HalClock::begin() {
  state.available = FREEINK_MCU_C3 ? gpio.deviceIsX3() : BoardConfig::ACTIVE.sensors.rtcAddr != 0;
}
XpHalClock* HalClock::readContext(XpHalClockServices& s) const {
  s = {const_cast<HalClock*>(this),
       [](void* ctx, XpHalCalendar* out) {
         if (!board_calendar(out)) return false;
         static_cast<HalClock*>(ctx)->lastReadMs = board_millis();
         return true;
       },
       board_millis};
  return &state;
}
void HalClock::setTimezone(const char* rule) {
  setenv("TZ", rule && *rule ? rule : "UTC0", 1);
  tzset();
  state.last_poll_ms = 0;
}
bool HalClock::cachedUtc(time_t& out, bool cachedOnly) const {
  XpHalClockServices s;
  readContext(s);
  if (cachedOnly) s.read = nullptr;
  int64_t utc;
  if (!xp_hal_clock_read(&state, &s, &utc)) return false;
  out = utc;
  return true;
}
bool HalClock::utcNow(time_t& out) const {
  if (!cachedUtc(out, false) || readAgeMs() >= 30000) return false;
  out += readAgeMs() / 1000;
  return true;
}
bool HalClock::localTime(struct tm& out, bool cachedOnly) const {
  time_t value;
  return cachedUtc(value, cachedOnly) && localtime_r(&value, &out);
}
bool HalClock::formatTime(char* buf, size_t n, bool use12, bool cachedOnly) const {
  struct tm t;
  return n >= (use12 ? 9u : 6u) && localTime(t, cachedOnly) && xp_hal_clock_format(buf, n, use12, t.tm_hour, t.tm_min);
}
extern "C" bool board_imu(uint32_t, float*);
XpHalTiltServices HalTiltSensor::services() {
  return {nullptr,
          [](void*, XpHalImuOp op) {
            float unused[2];
            return board_imu(op, unused);
          },
          [](void*, float* x, float* y) {
            float xy[2];
            if (!board_imu(4, xy)) return false;
            *x = xy[0];
            *y = xy[1];
            return true;
          },
          board_millis, event};
}
void HalTiltSensor::begin() {
  const auto s = services();
  xp_hal_tilt_begin(&state, &s);
}
#if FREEINK_DEVICE_EEGO_A4
extern "C" uint32_t board_eego_uid();
bool HalSystem::getEegoUid(uint32_t& uid) {
  uid = board_eego_uid();
  return true;
}
#endif
extern "C" const char* board_panic_reason();
const char* HalSystem::panicReason() { return board_panic_reason(); }

bool HalTiltSensor::deepSleep() {
  const auto s = services();
  return xp_hal_tilt_sleep(&state, &s);
}
