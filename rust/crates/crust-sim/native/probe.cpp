// One X3 cold start through the settled Home.
// All tables use the firmware headers. No app-test members are present.
#include <xp_display.h>

#include <atomic>
#include <cstdarg>
#include <cstdio>
#include <cstdlib>
#include <cstring>

#include "BleRust.h"
#include "boot.h"
#include "output.h"
#include "xp_epub_session.h"

extern "C" [[noreturn]] void unserved(const char* name) {
  std::printf("stop %s\n", name);
  flushOutput();
  std::_Exit(86);
}

void keyboardSlotTest();
void bindFiles(XpEpubLeaves&, XpClippingPhysical&);
extern "C" void crust_sim_turn(uint32_t, uint32_t, void (*)(bool), void (*)(uint32_t));
void renderPower(bool);
void startDrawing(XpAppResources&, XpAppRuntime&, XpEpubLeaves&);
void finishDisplay();
void startHome(const char*);
extern "C" void crust_sim_settings_slot();

extern XpDisplayBus bus;
extern XpHalDetectServices detection;
extern XpHalTiltServices imu;
void check(bool ok, const char* name) {
  if (!ok) {
    std::fprintf(stderr, "probe failed at %s\n", name);
    std::exit(1);
  }
}

namespace {
// Preserve the precise ABI of every unimplemented callback, even aggregate returns.
template <class T>
struct Missing;
template <class Result, class... Args>
struct Missing<Result (*)(Args...)> {
  template <const char* Name>
  static Result call(Args...) {
    unserved(Name);
  }
};
#define STOP(field)                               \
  do {                                            \
    static constexpr char name[] = #field;        \
    field = Missing<decltype(field)>::call<name>; \
  } while (false)

bleturner::rust::Services radio{};
bleturner::Config config{};
bleturner::Config loadedConfig{};
XpAppRuntime runtime{};
XpAppResources resources{};
XpEpubLeaves epub{};
XpClippingPhysical clipping{};

bool idleRadio(const char* name) {
  call(name);
  if (sample.radioRunning || sample.radioStopping) unserved(name);
  return false;
}

void boot(const char* samples, const char* image, const char* events, bool refuse) {
  std::puts("continuous X3 boot");
  readCase(samples);
  // Same radio selection as BlePageTurner/src/SdkRadio.cpp on the X3.
  radio.now = [] { return sample.loopTick; };
  radio.compiledIn = [] {
    call("radio.compiledIn");
    return true;
  };
  radio.running = [] {
    call("radio.running");
    return sample.radioRunning;
  };
  radio.stopping = [] {
    call("radio.stopping");
    return sample.radioStopping;
  };
  radio.hold = [](bool hold) {
    call("radio.hold");
    if (hold) unserved("radio.hold");
  };
  radio.scanning = [] { return idleRadio("radio.scanning"); };
  radio.connected = [] { return idleRadio("radio.connected"); };
  radio.connecting = [] { return idleRadio("radio.connecting"); };
  radio.profile = &bleturner::kX3Profile;
  call("xp_ble_init");
  bleturner::rust::xp_ble_init(&radio, &config);
  const bool recovery = setupSamples();
  mountCard(image, refuse);
  if (recovery) std::puts("log Recovery firmware mode (UP + POWER held at boot)");
  loadDocuments();
  adoptClock();
  static_assert(sizeof(loadedConfig) == 268);
  std::memcpy(&loadedConfig, settings + Field::ble, sizeof(loadedConfig));
  call("xp_ble_init");
  bleturner::rust::xp_ble_init(&radio, &loadedConfig);
  displayBegin(events);
  bindFiles(epub, clipping);
  epub.clipping_physical = &clipping;
  // Reader navigation uses the runtime callback. Route it to the same
  // coalescing host notification that crust_sim_turn drains after the loop.
  runtime.notify_render = [] {
    call("runtime.notify_render");
    XpAppEvent request{};
    request.kind = XP_APP_RENDER_REQUESTED;
    request.value.render_immediate = 1;
    check(xp_app_event(&request) == XP_APP_ACCEPTED, "render notification");
  };
  startDrawing(resources, runtime, epub);
  XpAppEvent event{};
  event.kind = XP_APP_NAVIGATE;
  event.value.navigate.kind = XP_APP_BOOT;
  std::puts("call xp_app_event");
  xp_app_event(&event);
  if (!recovery && !refuse) {
    startHome(events);
    // Charge elapsed time to the contacts immediately, then to the Rust
    // simulation clock at the next turn before polling the same stream.
    auto tick = [](uint32_t ms) { sample.loopTick = ms + sample.elapsedMs; };
    crust_sim_turn(sample.loopTick, sample.loops, renderPower, tick);
    while (sample.loopTick < endTick) {
      const auto before = sample.loopTick;
      const auto elapsed = sample.elapsedMs;
      sample.elapsedMs = 0;
      crust_sim_turn(elapsed, 0, renderPower, tick);
      if (sleeping) break;
      if (sample.loopTick == before && sample.captured && (heldButtons() & powerMask)) {
        sample.loopTick = nextContactTick();
        sample.elapsedMs = sample.loopTick - before;
      }
      // driver.rs consumes the Power release once, without waiting.
      check(sample.loopTick > before || (sample.captured && (releasedButtons() & powerMask)), "loop made no progress");
    }
  }
  check(sample.clock.empty() || sample.captured, "missing screenshot or unused clock calls");
  finishDisplay();
}
}  // namespace

extern "C" void protect_data();
int main(int argc, char** argv) {
  startOutput();
  protect_data();
#include "callbacks.inc"
  check(argc == 2 || argc == 5, "boot case, image and events");
  if (!std::strcmp(argv[1], "keyboard-slot-test")) keyboardSlotTest();
  if (std::strcmp(argv[1], "settings-slot-test") == 0) crust_sim_settings_slot();
  if (!std::strcmp(argv[1], "declined")) sourceTest = SourceTest::Refuse;
  if (!std::strcmp(argv[1], "stale")) sourceTest = SourceTest::Stale;
  if (argc == 5) boot(argv[2], argv[3], argv[4], std::strcmp(argv[1], "refuse") == 0);
  return argc == 5 ? 0 : 1;
}

void logPrintf(const char* level, const char* origin, const char* format, ...) {
  std::printf("log %s %s ", level, origin);
  va_list args;
  va_start(args, format);
  std::vprintf(format, args);
  va_end(args);
  std::puts("");
}
