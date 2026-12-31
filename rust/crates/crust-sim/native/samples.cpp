// A cold X3 case supplies the physical readings. Rust still decides wake,
// recovery key mapping, tilt readiness, calendar conversion and trusted time.
#include <xp_app.h>
#include <xp_hal.h>

#include <algorithm>
#include <charconv>
#include <fstream>
#include <sstream>

#include "boot.h"

CaseSamples sample{};
uint32_t endTick;
XpHalDetectServices detection{};
XpHalTiltServices imu{};

namespace {
struct Contact {
  uint32_t tick, mask;
};
std::vector<Contact> contacts;
struct RtcSample {
  uint32_t tick, seconds;
};
std::vector<RtcSample> rtcSeconds;
std::vector<uint32_t> ticks;
size_t cursor;
uint32_t now, pending, changed, stable, holdMs;
uint32_t reset[3], identity[2], wake[7], imuSamples[4], rtc[7];
int64_t floorNvs, floorRam, epoch;
uint32_t adopted;
XpHalTilt tilt;
XpHalClock clockState;

uint32_t raw(uint32_t at) {
  auto it = std::find_if(contacts.rbegin(), contacts.rend(), [at](Contact c) { return c.tick <= at; });
  if (it == contacts.rend()) unserved("buttons");
  return it->mask;
}
constexpr uint32_t debounceMs = 6;
void debounce() {
  if (pending != raw(now)) {
    pending = raw(now);
    changed = now;
  }
  if (now - changed >= debounceMs) stable = pending;
}
void update(void*) {
  call("wake.update");
  debounce();
}
void delay(uint32_t ms) {
  call("wake.delay");
  if (cursor == ticks.size() || ticks[cursor] < now || ticks[cursor] - now + 1 < ms || ticks[cursor] - now > ms)
    unserved("wake.delay");
  now = ticks[cursor];
}
uint32_t millisWake() {
  call("wake.millis");
  if (cursor == ticks.size()) unserved("wake.millis");
  return now = ticks[cursor++];
}
bool panic() {
  call("xp_hal_system_is_panic");
  return xp_hal_system_is_panic(reset[0], reset[1], reset[2]);
}
size_t systemCall(void*, XpHalSystemOp op) {
  switch (op) {
    case XP_HAL_SYSTEM_PANIC:
      call("system.panic");
      return panic();
    case XP_HAL_SYSTEM_CLEAR:
      call("system.clear");
      return reset[2] = 0;
    default:
      unserved("systemCall");
  }
}
void identify() {
  detection.read = [](bool cached) -> uint8_t {
    call("detection.read");
    return identity[cached];
  };
  detection.diagnostic = [](void*, uint32_t event, uint32_t value, uint32_t, uint32_t, uint32_t) {
    call("detection.log");
    check(event == 1 && value == 2, "X3 fingerprint");
    std::puts("log cached X3");
  };
  call("xp_hal_detect_x3");
  check(xp_hal_detect_x3(&detection), "X3");
}
void beginTilt() {
  imu.operation = [](void*, XpHalImuOp op) -> bool {
    call("imu.operation");
    switch (op) {
      case XP_HAL_IMU_BEGIN:
        return imuSamples[0];
      case XP_HAL_IMU_SLEEP:
        return imuSamples[1];
      case XP_HAL_IMU_HAS_GYRO:
        return imuSamples[2];
      default:
        unserved("imu.operation");
    }
  };
  imu.millis = []() {
    call("imu.millis");
    return now = imuSamples[3];
  };
  imu.diagnostic = [](void*, uint32_t event, uint32_t, uint32_t, uint32_t, uint32_t) {
    call("imu.log");
    std::printf("log tilt event %u\n", event);
  };
  call("xp_hal_tilt_begin");
  xp_hal_tilt_begin(&tilt, &imu);
  check(tilt.available == board[XP_SETTINGS_TILT], "tilt availability");
}
}  // namespace

uint32_t tick() { return now; }
void readCase(const char* path) {
  std::ifstream in(path);
  auto key = [&](const char* expected) {
    std::string tag;
    check(bool(in >> tag) && tag == expected, expected);
  };
  auto fields = [&](const char* name, auto& values) {
    key(name);
    for (auto& v : values) check(bool(in >> v), name);
  };
  fields("panic", reset);
  fields("identity", identity);
  fields("wake", wake);
  key("hold_ms");
  check(bool(in >> holdMs), "hold_ms");
  key("wake_ticks");
  std::string line;
  std::getline(in, line);
  std::istringstream row(line);
  for (uint32_t t; row >> t;) ticks.push_back(t);
  check(row.eof() && !ticks.empty(), "wake_ticks");
  now = ticks.front();
  key("buttons");
  std::getline(in, line);
  row = std::istringstream(line);
  for (Contact c; row >> c.tick;) {
    check(bool(row >> c.mask) && (contacts.empty() || contacts.back().tick < c.tick), "buttons");
    contacts.push_back(c);
  }
  check(row.eof() && !contacts.empty(), "buttons");
  fields("imu", imuSamples);
  fields("rtc", rtc);
  key("time");
  check(bool(in >> floorNvs >> epoch), "time");
  key("battery_percent");
  check(bool(in >> sample.charge) && sample.charge <= 100, "battery_percent");
  key("busy");
  std::getline(in, line);
  row.clear();
  row.str(line);
  for (unsigned value; row >> value;) {
    check(value <= 1, "busy level");
    sample.busy.push_back(value);
  }
  check(row.eof() && !sample.busy.empty(), "busy");
  key("services");
  check(bool(in >> sample.radioRunning >> sample.radioStopping >> sample.wifi >> sample.usb >> sample.console),
        "services");
  key("render");
  check(bool(in >> sample.loops >> sample.frequency >> sample.capacity), "render");
  key("navigation");
  check(bool(in >> sample.allowSleepAt >> sample.loopTick >> sample.powerStart), "navigation");
  key("board");
  for (int i = 0; i <= XP_SETTINGS_CLOCK; ++i) check(bool(in >> board[i]), "board");
  key("defaults");
  std::string hex;
  check(bool(in >> hex) && hex.size() == 2 * settingsBytes, "defaults");
  for (size_t i = 0; i < hex.size(); i += 2) {
    auto start = hex.data() + i;
    auto result = std::from_chars(start, start + 2, settings[i / 2], 16);
    check(result.ec == std::errc{} && result.ptr == start + 2, "defaults byte");
  }
  if (in >> line) {
    if (line == "inject_grid") {
      check(bool(in >> sample.injectGrid >> line) && sample.injectGrid, "Grid injection");
    } else if (line == "rtc_seconds") {
      std::getline(in, line);
      row = std::istringstream(line);
      for (RtcSample s; row >> s.tick;) {
        check(bool(row >> s.seconds) && (rtcSeconds.empty() || s.tick >= rtcSeconds.back().tick), "RTC sample");
        rtcSeconds.push_back(s);
      }
      check(row.eof() && !rtcSeconds.empty() && bool(in >> line), "RTC samples");
    }
    if (line == "clock") {
      std::getline(in, line);
      row = std::istringstream(line);
      for (CaseSamples::ClockCall entry; row >> entry.begin;) {
        check(bool(row >> entry.end >> entry.ms) && entry.begin < entry.end, "clock call");
        sample.clock.push_back(entry);
      }
      check(row.eof() && !sample.clock.empty() && bool(in >> line), "clock trace");
    }
    check(line == "until" && bool(in >> endTick) && endTick > contacts.back().tick && !(in >> line), "case duration");
  }
}
uint32_t wakeReason() {
  call("xp_hal_wake_reason");
  return xp_hal_wake_reason(wake[0], wake[1], wake[2], wake[3], wake[4], wake[5], wake[6]);
}

uint8_t heldButtons() { return stable; }
uint8_t contactsAt(uint32_t at) { return raw(at); }
static uint8_t pressed, released;
static uint32_t started, finished;
uint32_t buttonDuration() { return (stable ? now : finished) - started; }
uint8_t pressedButtons() { return pressed; }
uint8_t releasedButtons() { return released; }
// A held screenshot consumes the turn before the ordinary idle wait.
// Only a recorded edge or the existing debounce threshold can change it.
uint32_t nextContactTick() {
  auto next = endTick;
  for (auto contact : contacts) {
    if (contact.tick > now) {
      next = contact.tick;
      break;
    }
  }
  if (pending != stable) next = std::min(next, changed + debounceMs);
  return next;
}
void pollButtons() {
  now = sample.loopTick;
  auto last = stable;
  debounce();
  pressed = stable & ~last;
  released = last & ~stable;
  if (pressed & powerMask) sample.powerStart = now;
  if (pressed && !last) started = now;
  if (released && !stable) finished = now;
  if (pressed || released) std::printf("button %u %u %u\n", now, pressed, released);
}
void tiltContext(XpHalTiltContext* out) {
  call("runtime.tilt_context");
  *out = {&tilt, imu};
}
bool setupSamples() {
  call("xp_hal_system_begin");
  xp_hal_system_begin(nullptr, systemCall);
  constexpr uint8_t data[] = "123456789";
  call("xp_fnv1a64");
  const auto digest = xp_fnv1a64(data, sizeof(data) - 1);
  call("xp_fnv1a64");
  check(digest == xp_fnv1a64(data, sizeof(data) - 1), "FNV");
  call("xp_crc32");
  check(xp_crc32(data, sizeof(data) - 1) == 0xcbf43926, "CRC32");
  call("xp_abi_version");
  check(xp_abi_version() == 1, "ABI");
  std::puts("log RUST ABI version 1, self-check OK");
  check(!panic(), "cold start");
  identify();
  check(wakeReason() == 0, "power button");
  XpHalWakeServices buttons{nullptr,
                            [](void*) {
                              call("wake.pressed");
                              return bool(raw(now) & (1u << 6));
                            },
                            [](void*) {
                              call("wake.debounce");
                              return stable != pending;
                            },
                            update,
                            millisWake,
                            delay};
  call("xp_hal_verify_wake");
  check(xp_hal_verify_wake(&buttons, holdMs) && cursor == ticks.size(), "power held");
  call("xp_input_button");
  bool recovery = xp_input_button(4, 3, 0, 0);
  beginTilt();
  size_t written{};
  call("xp_hal_system_save");
  xp_hal_system_save(nullptr, systemCall, &written);
  return recovery;
}

static XpHalTimeServices clockServices() {
  XpHalTimeServices time{[]() {
                           call("time.now");
                           return epoch + (now - adopted) / 1000;
                         },
                         []() {
                           call("time.read_floor");
                           return floorNvs;
                         },
                         [](int64_t v) {
                           call("time.write_floor");
                           floorNvs = v;
                         },
                         [](int64_t v) {
                           call("time.raise_floor");
                           return floorRam = std::max(floorRam, v);
                         },
                         [](int64_t v) {
                           call("time.set_time");
                           epoch = v;
                           adopted = now;
                         }};

  return time;
}

namespace trustedtime {
void note() {
  now = sample.loopTick;
  auto services = clockServices();
  xp_hal_time_note(&services);
}
}  // namespace trustedtime

void adoptClock() {
  clockState.available = board[XP_SETTINGS_CLOCK];
  XpHalClockServices clock{nullptr,
                           [](void*, XpHalCalendar* c) {
                             call("rtc.read");
                             *c = {uint16_t(rtc[1]), uint8_t(rtc[2]), uint8_t(rtc[3]),
                                   uint8_t(rtc[4]),  uint8_t(rtc[5]), uint8_t(rtc[6])};
                             return true;
                           },
                           []() {
                             call("rtc.millis");
                             return now = rtc[0];
                           }};
  auto services = clockServices();
  int64_t utc{};
  call("xp_hal_clock_read");
  check(xp_hal_clock_read(&clockState, &clock, &utc), "read RTC");
  call("xp_hal_time_adopt");
  xp_hal_time_adopt(&services, utc);
  call("xp_hal_time_init");
  xp_hal_time_init(&services);
  check(floorNvs == utc && epoch == utc, "RTC adoption");
}

extern "C" int64_t sampledEpoch() {
  if (rtcSeconds.empty()) return epoch + (sample.loopTick - adopted) / 1000;
  for (auto it = rtcSeconds.rbegin(); it != rtcSeconds.rend(); ++it) {
    if (it->tick <= sample.loopTick) return epoch + it->seconds;
  }
  return epoch;
}
