// A cold X3 case supplies the physical readings. Rust still decides wake,
// recovery key mapping, tilt readiness, calendar conversion and trusted time.
#include <xp_app.h>
#include <xp_hal.h>

#include <algorithm>
#include <charconv>
#include <fstream>
#include <sstream>

#include "boot.h"

namespace {
struct Contact {
  uint32_t tick, mask;
};
std::vector<Contact> contacts;
std::vector<uint32_t> ticks;
size_t cursor;
uint32_t now, pending, changed, stable, holdMs;
uint32_t reset[3], identity[2], wake[7], imu[4], rtc[7];
int64_t floorNvs, floorRam, epoch;
uint32_t adopted;
XpHalTilt tilt;
XpHalClock clockState;

uint32_t raw() {
  auto it = std::find_if(contacts.rbegin(), contacts.rend(), [](Contact c) { return c.tick <= now; });
  if (it == contacts.rend()) unserved("buttons");
  return it->mask;
}
void update(void*) {
  call("wake.update");
  if (pending != raw()) {
    pending = raw();
    changed = now;
  }
  if (now - changed > 5) stable = pending;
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
  XpHalDetectServices detection{};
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
  XpHalTiltServices sensor{};
  sensor.operation = [](void*, XpHalImuOp op) -> bool {
    call("imu.operation");
    switch (op) {
      case XP_HAL_IMU_BEGIN:
        return imu[0];
      case XP_HAL_IMU_SLEEP:
        return imu[1];
      case XP_HAL_IMU_HAS_GYRO:
        return imu[2];
      default:
        unserved("imu.operation");
    }
  };
  sensor.read = [](void*, float*, float*) -> bool { unserved("imu.read"); };
  sensor.millis = []() {
    call("imu.millis");
    return now = imu[3];
  };
  sensor.diagnostic = [](void*, uint32_t event, uint32_t, uint32_t, uint32_t, uint32_t) {
    call("imu.log");
    std::printf("log tilt event %u\n", event);
  };
  call("xp_hal_tilt_begin");
  xp_hal_tilt_begin(&tilt, &sensor);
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
  fields("imu", imu);
  fields("rtc", rtc);
  key("time");
  check(bool(in >> floorNvs >> epoch), "time");
  key("battery_percent");
  unsigned charge;
  check(bool(in >> charge) && charge <= 100, "battery_percent");
  key("board");
  for (int i = 0; i <= XP_SETTINGS_CLOCK; ++i) check(bool(in >> board[i]), "board");
  key("defaults");
  std::string hex;
  check(bool(in >> hex) && hex.size() == 2 * sizeof(settings), "defaults");
  for (size_t i = 0; i < hex.size(); i += 2) {
    auto start = hex.data() + i;
    auto result = std::from_chars(start, start + 2, settings[i / 2], 16);
    check(result.ec == std::errc{} && result.ptr == start + 2, "defaults byte");
  }
  check(!(in >> line), "unexpected sample");
}
uint32_t wakeReason() {
  call("xp_hal_wake_reason");
  return xp_hal_wake_reason(wake[0], wake[1], wake[2], wake[3], wake[4], wake[5], wake[6]);
}

struct ButtonLayout {
  uint8_t front[4], orientation, follow, side, sideFollow;
};
extern "C" ButtonLayout xp_native_button_layout() {
  call(__func__);
  return {{settings[Field::frontButtonBack], settings[Field::frontButtonConfirm], settings[Field::frontButtonLeft],
           settings[Field::frontButtonRight]},
          settings[Field::orientation],
          uint8_t((settings[Field::frontButtonFollowOrientation] != 0) | (board[XP_SETTINGS_TOUCH] << 1)),
          settings[Field::sideButtonLayout],
          settings[Field::sideButtonFollowOrientation]};
}
extern "C" bool xp_native_button_probe(uint8_t slot, uint8_t edge) {
  call(__func__);
  if (edge != 3 || slot >= 7) unserved(__func__);
  return stable & (1u << slot);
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
                              return bool(raw() & (1u << 6));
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
  int64_t utc{};
  call("xp_hal_clock_read");
  check(xp_hal_clock_read(&clockState, &clock, &utc), "read RTC");
  call("xp_hal_time_adopt");
  xp_hal_time_adopt(&time, utc);
  call("xp_hal_time_init");
  xp_hal_time_init(&time);
  check(floorNvs == utc && epoch == utc, "RTC adoption");
}
