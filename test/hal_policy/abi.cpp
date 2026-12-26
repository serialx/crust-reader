#include <xp_hal.h>

#include <cassert>
#include <cstdio>
#include <cstring>

static_assert(sizeof(XpHalLight) == 2);
static_assert(sizeof(XpHalTilt) == 24);
static_assert(sizeof(XpHalClock) == 16);
static_assert(sizeof(XpHalCalendar) == 8);
static_assert(sizeof(XpHalPower) == 8);
static_assert(sizeof(XpHalBattery) == 8);
static_assert(sizeof(XpHalInput) == 4);

static uint32_t clockNow;
static unsigned clockReads;

static void checkWakeHold() {
  uint32_t releaseAt = 399;
  XpHalWakeServices wake{&releaseAt,
                         [](void* ctx) { return clockNow < *static_cast<uint32_t*>(ctx); },
                         [](void*) { return false; },
                         [](void*) {},
                         [] { return clockNow; },
                         [](uint32_t ms) { clockNow += ms; }};
  clockNow = 100;
  assert(!xp_hal_verify_wake(&wake, 400));
  releaseAt = 401;
  clockNow = 100;
  assert(xp_hal_verify_wake(&wake, 400) && clockNow == 400);
  releaseAt = 520;
  clockNow = 500;
  assert(xp_hal_verify_wake(&wake, 400) && clockNow == 510);
}

static void checkCachedClock() {
  XpHalClock state{60, 100, true, true};
  XpHalClockServices services{nullptr, nullptr, [] { return clockNow; }};
  int64_t utc = -1;
  clockNow = 10099;
  assert(xp_hal_clock_read(&state, &services, &utc) && utc == 60);
  clockNow = 10100;
  assert(!xp_hal_clock_read(&state, &services, &utc));
  assert(state.last_poll_ms == 100 && state.utc == 60 && state.cached);
  services.read = [](void*, XpHalCalendar* date) {
    ++clockReads;
    *date = {1970, 1, 1, 0, 2, 0};
    return true;
  };
  assert(xp_hal_clock_read(&state, &services, &utc) && utc == 120);
  assert(clockReads == 1 && state.last_poll_ms == clockNow);

  clockNow += 10000;
  services.read = [](void*, XpHalCalendar*) {
    ++clockReads;
    return false;
  };
  assert(xp_hal_clock_read(&state, &services, &utc) && utc == 120);
  const auto afterFailure = state;
  assert(afterFailure.last_poll_ms == clockNow && clockReads == 2);
  ++clockNow;
  auto ordinary = state;
  int64_t ordinaryUtc = -1;
  assert(xp_hal_clock_read(&ordinary, &services, &ordinaryUtc));
  services.read = nullptr;
  assert(xp_hal_clock_read(&state, &services, &utc));
  assert(utc == ordinaryUtc && utc == 120 && clockReads == 2);
  assert(state.utc == afterFailure.utc && state.last_poll_ms == afterFailure.last_poll_ms);
  assert(state.cached == afterFailure.cached && state.available == afterFailure.available);
}

int main() {
  checkWakeHold();
  checkCachedClock();
  assert(!xp_hal_secret(nullptr));
  assert(!xp_hal_tilt_wake(nullptr, nullptr));
  assert(!xp_hal_tilt_sleep(nullptr, nullptr));
  assert(!xp_hal_power_lock(nullptr, nullptr));
  assert(!xp_hal_clock_read(nullptr, nullptr, nullptr));
  assert(!xp_hal_clock_sync(nullptr, nullptr));
  assert(!xp_hal_usb_begin(nullptr));
  assert(xp_hal_read_string(nullptr, 10) == 0);
  assert(!xp_hal_time_wait(0, 0));
  assert(xp_hal_time_wait(5, 0xfffffff0));
  assert(!xp_hal_time_wait(0xfffffff0, 5));
  for (unsigned hour = 0; hour < 24; ++hour) {
    for (unsigned minute = 0; minute < 60; ++minute) {
      char expected[16], actual[16];
      snprintf(expected, sizeof(expected), "%02u:%02u", hour, minute);
      assert(xp_hal_clock_format(actual, sizeof(actual), false, hour, minute));
      assert(strcmp(expected, actual) == 0);
      snprintf(expected, sizeof(expected), "%u:%02u %s", hour % 12 ? hour % 12 : 12, minute, hour >= 12 ? "PM" : "AM");
      assert(xp_hal_clock_format(actual, sizeof(actual), true, hour, minute));
      assert(strcmp(expected, actual) == 0);
    }
  }
}
