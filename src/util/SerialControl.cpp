#include "SerialControl.h"

#ifdef ENABLE_SERIAL_CONTROL
#include <GfxRenderer.h>
#include <HalDisplay.h>
#include <HalGPIO.h>
#include <Logging.h>
#include <SerialInput.h>
#include <esp_attr.h>
#include <esp_random.h>

#include <algorithm>
#include <cerrno>
#include <cstdlib>
#include <cstring>
#include <iterator>

#include "MappedInputManager.h"
#include "activities/ActivityManager.h"
#include "activities/RenderLock.h"

extern GfxRenderer renderer;
extern MappedInputManager mappedInputManager;

extern "C" const char* xp_app_control_state(bool* busy);

void ActivityManager::getControlState(ControlState& state) const {
  state.requested = controlRequested.load();
  state.completed = controlCompleted.load();
  RenderLock lock(RenderLock::Mode::Try);
  if (!lock.ownsLock()) return;
  bool busy = true;
  const char* name = xp_app_control_state(&busy);
  if (!name) return;
  snprintf(state.activity, sizeof(state.activity), "%s", name);
  state.orientation = static_cast<uint8_t>(renderer.getOrientation());
  state.reader = getScreenshotInfo();
  state.available = true;
  state.busy = busy || state.requested != state.completed;
}

namespace {
static_assert(HalGPIO::BTN_POWER < SerialInput::MAX_BUTTONS);
// Keep the guard separate from the ordinary silent-restart routing state.
constexpr uint32_t SLEEP_RESTART = 0x534C5052;
RTC_NOINIT_ATTR uint32_t sleepGuard;
bool screenshotRequested = false;
char line[128];
uint8_t lineLength = 0;
bool discarding = false;
uint32_t lastByteAt = 0;
uint32_t bootId = 0;

void error(uint32_t id, const char* reason) {
  LOG_INF("CTL", "id=%lu boot=%lu event=ERROR reason=%s", static_cast<unsigned long>(id),
          static_cast<unsigned long>(bootId), reason);
}

uint32_t lastId = 0;
uint32_t activeId = 0;
MappedInputManager::Button activeButton = MappedInputManager::Button::Back;

struct ButtonName {
  const char* name;
  MappedInputManager::Button button;
};
static constexpr ButtonName BUTTONS[] = {
    {"BACK", MappedInputManager::Button::Back},
    {"CONFIRM", MappedInputManager::Button::Confirm},
    {"LEFT", MappedInputManager::Button::Left},
    {"RIGHT", MappedInputManager::Button::Right},
    {"UP", MappedInputManager::Button::Up},
    {"DOWN", MappedInputManager::Button::Down},
    {"NAV_NEXT", MappedInputManager::Button::NavNext},
    {"NAV_PREVIOUS", MappedInputManager::Button::NavPrevious},
    {"PAGE_FORWARD", MappedInputManager::Button::PageForward},
    {"PAGE_BACK", MappedInputManager::Button::PageBack},
};

// Ends the active hold. A button already down gets a suppressed release so
// long-press and release-suppression state in MappedInputManager stays paired.
void endHold() {
  const bool power = serialInput.down() & (1u << HalGPIO::BTN_POWER);
  if (serialInput.releaseEarly() && !power) mappedInputManager.suppressControlRelease(activeButton);
  activeId = 0;
}

bool number(const char* text, uint32_t& value) {
  if (!text || !*text) return false;
  for (const char* c = text; *c; ++c)
    if (*c < '0' || *c > '9') return false;
  errno = 0;
  const unsigned long parsed = strtoul(text, nullptr, 10);
  if (errno || parsed > UINT32_MAX) return false;
  value = parsed;
  return true;
}

void state(uint32_t id) {
  ActivityManager::ControlState snapshot;
  activityManager.getControlState(snapshot);
  LOG_INF("CTL",
          "id=%lu boot=%lu event=STATE available=%d busy=%d activity=%s requested=%lu completed=%lu "
          "orientation=%u reader=%u spine=%d page=%d pages=%d",
          static_cast<unsigned long>(id), static_cast<unsigned long>(bootId), snapshot.available,
          snapshot.busy || serialInput.active(), snapshot.available ? snapshot.activity : "unknown",
          static_cast<unsigned long>(snapshot.requested), static_cast<unsigned long>(snapshot.completed),
          snapshot.orientation, static_cast<unsigned int>(snapshot.reader.readerType), snapshot.reader.spineIndex,
          snapshot.reader.currentPage, snapshot.reader.totalPages);
}

void screenshot() {
  ActivityManager::ControlState snapshot;
  activityManager.getControlState(snapshot);
  if (serialInput.active() || snapshot.busy || !snapshot.available) {
    error(0, "BUSY");
    return;
  }
  // Use the existing Rust console retry state and detached-row capture.
  const unsigned rotation = ((snapshot.orientation + 1u) % 4u) * 90u;
  logSerial.printf("\nSCREENSHOT_META:1:%u:%u:%u:%u:%u\n", display.getDisplayWidth(), display.getDisplayHeight(),
                   display.getDisplayWidthBytes(), rotation, display.isInverted() ? 1u : 0u);
  screenshotRequested = true;
}

void dispatch() {
  if (strncmp(line, "CMD:", 4) != 0) return;
  char* context = nullptr;
  const char* verb = strtok_r(line + 4, " \t", &context);
  if (!verb) {
    error(0, "SYNTAX");
    return;
  }
  const char* idText = strtok_r(nullptr, " \t", &context);
  if (strcmp(verb, "SCREENSHOT") == 0 && !idText) {
    screenshot();
    return;
  }
  uint32_t id = 0;
  const bool discovery = strcmp(verb, "INFO") == 0;
  if (!number(idText, id) || (id == 0 && !discovery)) {
    error(0, "ID_REQUIRED");
    return;
  }
  if (id != 0) {
    if (id <= lastId) {
      error(id, "STALE_ID");
      return;
    }
    lastId = id;
  }
  const char* arg = strtok_r(nullptr, " \t", &context);
  const char* durationText = strtok_r(nullptr, " \t", &context);
  if (strtok_r(nullptr, " \t", &context)) {
    error(id, "SYNTAX");
    return;
  }
  if (strcmp(verb, "ARM_SLEEP_RESTART") == 0 && !arg) {
    if (serialInput.active() || gpio.physicalInputActive()) {
      error(id, "BUSY");
      return;
    }
    sleepGuard = SLEEP_RESTART;
    LOG_INF("CTL", "id=%lu boot=%lu event=ARMED", static_cast<unsigned long>(id), static_cast<unsigned long>(bootId));
    return;
  }
  if (strcmp(verb, "PRESS") == 0) {
    uint32_t duration = SerialInput::DEFAULT_HOLD_MS;
    if (!arg || (durationText && !number(durationText, duration)) || duration < SerialInput::MIN_HOLD_MS ||
        duration > SerialInput::MAX_HOLD_MS) {
      error(id, "SYNTAX");
      return;
    }
    ActivityManager::ControlState snapshot;
    activityManager.getControlState(snapshot);
    if (serialInput.active() || snapshot.busy || !snapshot.available || gpio.physicalInputActive()) {
      error(id, "BUSY");
      return;
    }
    const auto* entry = std::find_if(std::begin(BUTTONS), std::end(BUTTONS),
                                     [arg](const ButtonName& candidate) { return strcmp(arg, candidate.name) == 0; });
    const bool power = SerialControl::sleepRestartArmed() && strcmp(arg, "POWER") == 0;
    const int physical = power                        ? HalGPIO::BTN_POWER
                         : entry == std::end(BUTTONS) ? -1
                                                      : mappedInputManager.controlButton(entry->button);
    if (physical < 0) {
      error(id, "UNSUPPORTED_BUTTON");
      return;
    }
    if (!serialInput.start(static_cast<uint8_t>(physical), duration)) {
      error(id, "UNSUPPORTED_BUTTON");
      return;
    }
    activeId = id;
    if (!power) activeButton = entry->button;
    LOG_INF("CTL", "id=%lu boot=%lu event=ACCEPTED button=%s hold_ms=%lu", static_cast<unsigned long>(id),
            static_cast<unsigned long>(bootId), arg, static_cast<unsigned long>(duration));
    return;
  }
  if (arg || durationText) {
    error(id, "SYNTAX");
    return;
  }
  if (strcmp(verb, "INFO") == 0) {
    LOG_INF("CTL", "id=%lu boot=%lu event=INFO protocol=1 last_id=%lu min_hold=%lu max_hold=%lu",
            static_cast<unsigned long>(id), static_cast<unsigned long>(bootId), static_cast<unsigned long>(lastId),
            static_cast<unsigned long>(SerialInput::MIN_HOLD_MS), static_cast<unsigned long>(SerialInput::MAX_HOLD_MS));
    for (const auto& entry : BUTTONS) {
      if (mappedInputManager.controlButton(entry.button) >= 0)
        LOG_INF("CTL", "id=%lu boot=%lu event=BUTTON name=%s", static_cast<unsigned long>(id),
                static_cast<unsigned long>(bootId), entry.name);
    }
  } else if (strcmp(verb, "STATE") == 0) {
    state(id);
  } else if (strcmp(verb, "CANCEL") == 0) {
    if (activeId) {
      LOG_INF("CTL", "id=%lu boot=%lu event=CANCELLED", static_cast<unsigned long>(activeId),
              static_cast<unsigned long>(bootId));
    }
    endHold();
    LOG_INF("CTL", "id=%lu boot=%lu event=CANCELLED", static_cast<unsigned long>(id),
            static_cast<unsigned long>(bootId));
  } else
    error(id, "UNKNOWN_COMMAND");
}
}  // namespace

bool SerialControl::sleepRestartArmed() { return sleepGuard == SLEEP_RESTART; }

bool SerialControl::consumeSleepRestart() {
  const bool armed = sleepRestartArmed();
  sleepGuard = 0;
  return armed;
}

extern "C" void xp_native_sleep_result(bool fallback, bool page) {
  if (SerialControl::sleepRestartArmed()) {
    LOG_INF("SLPD", "screen=%s", fallback ? "default" : page ? "page+picture" : "picture-only");
  }
}

void SerialControl::beginFrame() {
  if (!bootId) {
    bootId = esp_random();
    if (!bootId) bootId = 1;
  }
  serialInput.beginFrame(millis());
}

// Called after the physical poll but before activity dispatch.
bool SerialControl::serviceInput() {
  if (activeId && gpio.physicalInputActive()) {
    error(activeId, "INTERRUPTED");
    endHold();
  }
  return screenshotRequested;
}

void SerialControl::captureFinished() { screenshotRequested = false; }

static void readCommand() {
  // lastByteAt is when the loop last read, not when bytes arrived. A slow loop
  // may leave the rest of the line buffered, so time out only once RX is empty.
  if (lineLength && logSerial.available() <= 0 && static_cast<uint32_t>(millis() - lastByteAt) > 1000) {
    lineLength = 0;
    discarding = true;
    error(0, "PARTIAL_TIMEOUT");
  }
  for (unsigned int budget = 0; budget < 64 && logSerial.available() > 0; ++budget) {
    const int c = logSerial.read();
    lastByteAt = millis();
    if (c == '\r') continue;
    if (c == '\n') {
      if (!discarding) {
        line[lineLength] = '\0';
        dispatch();
      }
      lineLength = 0;
      discarding = false;
      return;
    }
    if (discarding) continue;
    if (c < 32 || c > 126 || lineLength == sizeof(line) - 1) {
      discarding = true;
      lineLength = 0;
      error(0, "INVALID_LINE");
    } else
      line[lineLength++] = static_cast<char>(c);
  }
}

void SerialControl::endFrame() {
  if (activeId && activityManager.requiresExclusiveStorageLoop()) {
    error(activeId, "INTERRUPTED");
    endHold();
  }
  if (activeId && serialInput.released()) {
    LOG_INF("CTL", "id=%lu boot=%lu event=INPUT_DONE held_ms=%lu", static_cast<unsigned long>(activeId),
            static_cast<unsigned long>(bootId), static_cast<unsigned long>(serialInput.heldMs(millis())));
    activeId = 0;
  }
  // Query Rust only between app iterations. Leave retries to the console service.
  if (!screenshotRequested) readCommand();
}
#endif
