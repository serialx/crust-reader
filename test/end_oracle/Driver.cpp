// One process per implementation. No log records contain document or path bytes.
#undef XP_APP_TEST
#include <xp_app.h>
#include <xp_ffi.h>
#include <xp_settings.h>
#include <xp_settings_shell.h>

#include <atomic>
#include <cstdint>
#include <cstdio>
#include <cstdlib>
#include <cstring>
#include <ctime>
#include <memory>
#include <mutex>
#include <string>

int fault;
enum Task { Free, Loop, Render, Other };
Task task = Loop, holder = Free;
int critical, powerDepth;
extern "C" bool fault_is(int n) { return fault == n; }
extern "C" void trace(const char* event, int64_t a = 0, int64_t b = 0, int64_t c = 0) {
  std::printf("%s %lld %lld %lld t%d r%d m%d p%d\n", event, (long long)a, (long long)b, (long long)c, task, holder,
              critical, powerDepth);
}
void start(const char* name, int id = 0) { std::printf("@ %s %d\n", name, id); }
uint32_t digest(const void* data, size_t n) {
  uint32_t sum = 0;
  for (size_t i = 0; i < n; ++i) sum = 31 * sum + static_cast<const uint8_t*>(data)[i];
  return sum;
}
void logLine(const char* level, const char* tag, const char* format) {
  trace(level, digest(tag, strlen(tag)), digest(format, strlen(format)));
}
#define LOG_ERR(tag, format, ...) logLine("error", tag, format)
#define LOG_INF(tag, format, ...) logLine("info", tag, format)
#define LOG_DBG(tag, format, ...) logLine("debug", tag, format)
#define CRUST_PRODUCT_NAME "test"

struct Scenario {
  int wake = 0, target = -1, payload = 0, board = 0, pins = 0, frame = 0;
  bool panic = false, recovery = false, hold = true, sd = true, touch = false, rtc = false, usb = false;
  bool click = false, show = true, path = true, reader = true, back = false, held = false;
  bool slide = false, light = true, restore = true, toggle = false;
  int count = 0, refuse = 0, failSave = 0, reject = -1, upgrades = 0, missing = -1, invalid = -1;
  int themeWait = 0, style = -1, language = 2;
  bool band = false, paint = true, build = true, current = true, secondWaiter = false;
} scenario;

// clang-format off
#include "Stores.h"
#include "Manager.h"
#include "Boot.h"
#include "Reentry.h"
// clang-format on

int main(int argc, char** argv) {
  if (argc != 3) return 2;
  fault = std::atoi(argv[2]);
  start("init");
#if CROSSPOINT_VECTOR_FONTS
  if (strcmp(argv[1], "vector")) return 2;
  activityManager.begin({});
  sdFontSystem.enabled = true;
  start("vector.failed");
  activityManager.loop();
  start("vector.busy");
  {
    RenderLock guard;
    task = Other;
    try {
      activityManager.loop();
    } catch (Assertion&) {
      trace("blocked");
    }
    task = Loop;
  }
  start("vector.success");
  sdFontSystem.recovered = true;
  activityManager.loop();
#else
  if (!strcmp(argv[1], "reentry")) {
    activityManager.requestUpdateAndWait();
    activityManager.begin({});
    reentryCases();
  } else if (!strcmp(argv[1], "setup")) {
    setupCases();
  } else if (!strcmp(argv[1], "route")) {
    routeCases();
  } else {
    return 2;
  }
#endif
  trace("end", notifications[Loop], notifications[Render]);
  // The firmware singleton intentionally asserts on destruction.
  std::fflush(stdout);
  std::_Exit(0);
}
