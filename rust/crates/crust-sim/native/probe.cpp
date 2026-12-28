// X3 cold start through the first button read, or the Boot activity alone.
// All tables use the firmware headers. No app-test members are present.
#include <atomic>
#include <cstdarg>
#include <cstdio>
#include <cstdlib>
#include <cstring>

#include "BleRust.h"
#include "Branding.h"
#include "xp_epub_session.h"

extern "C" [[noreturn]] void unserved(const char* name) {
  std::printf("stop %s\n", name);
  std::exit(86);
}

namespace {
void check(bool ok, const char* name) {
  if (!ok) {
    std::fprintf(stderr, "probe failed at %s\n", name);
    std::exit(1);
  }
}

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
XpHalDetectServices detection{};
XpHalWakeServices wake{};
XpLoadedFonts fonts{};
std::atomic<uint32_t> generation{};
XpAppRuntime runtime{};
XpAppResources resources{};
XpEpubLeaves epub{};
XpClippingPhysical clipping{};
const void* fontOwner = &fonts;

bool panic() {
  std::puts("call xp_hal_system_is_panic");
  return xp_hal_system_is_panic(false, false, 0);
}

size_t systemCall(void*, XpHalSystemOp op) {
  static uint32_t marker = 0;
  switch (op) {
    case XP_HAL_SYSTEM_PANIC:
      std::puts("call system.panic");
      return panic();
    case XP_HAL_SYSTEM_CLEAR:
      std::puts("call system.clear");
      marker = 0;
      return marker;
    default:
      unserved("systemCall");
  }
}

void setupProbe() {
  std::puts("setup probe, no Home frame drawn");
  std::puts("call xp_font_registry_init");
  xp_font_registry_init(&fonts, &generation, nullptr);
  radio.profile = &bleturner::kX3Profile;
  std::puts("call xp_ble_init");
  bleturner::rust::xp_ble_init(&radio, &config);
  std::puts("call xp_hal_system_begin");
  xp_hal_system_begin(nullptr, systemCall);
  constexpr uint8_t data[] = "123456789";
  std::puts("call xp_fnv1a64");
  const auto digest = xp_fnv1a64(data, sizeof(data) - 1);
  std::puts("call xp_fnv1a64");
  check(digest == xp_fnv1a64(data, sizeof(data) - 1), "FNV");
  std::puts("call xp_crc32");
  check(xp_crc32(data, sizeof(data) - 1) == 0xcbf43926, "CRC32");
  std::puts("call xp_abi_version");
  check(xp_abi_version() == 1, "ABI");
  std::puts("log RUST ABI version 1, self-check OK");
  check(!panic(), "cold start");
  detection.read = [](bool cached) -> uint8_t {
    std::puts("call detection.read");
    return cached ? 2 : 0;
  };
  detection.diagnostic = [](void*, uint32_t event, uint32_t value, uint32_t, uint32_t, uint32_t) {
    std::puts("call detection.log");
    check(event == 1 && value == 2, "X3 fingerprint");
    std::puts("log cached X3");
  };
  std::puts("call xp_hal_detect_x3");
  check(xp_hal_detect_x3(&detection), "X3");
  std::puts("call xp_hal_wake_reason");
  check(xp_hal_wake_reason(false, false, true, true, false, false, true) == 0, "power button");
  std::puts("call xp_hal_verify_wake");
  xp_hal_verify_wake(&wake, 400);
}

bool rendering;
bool model;
bool pending;
void bootProbe() {
  std::puts("Boot probe, omits setup and font discovery, no Home frame drawn");
  resources.font_owner = &fontOwner;
  resources.language = []() -> uint8_t {
    std::puts("call resources.language");
    return 0;  // English on the blank public X3 card.
  };
  epub.clipping_physical = &clipping;
  runtime.render_lock = []() -> void* {
    check(!rendering, "recursive render lock");
    std::puts("call render.lock");
    rendering = true;
    return &rendering;
  };
  runtime.render_unlock = [](void* token) {
    check(rendering && token == &rendering, "render unlock");
    std::puts("call render.unlock");
    rendering = false;
  };
  runtime.model_lock = [] {
    check(!model, "recursive model lock");
    std::puts("call model.lock");
    model = true;
  };
  runtime.model_unlock = [] {
    check(model, "model unlock");
    std::puts("call model.unlock");
    model = false;
  };
  runtime.notify_render = [] {
    std::puts("request refresh");
    pending = true;
  };
  XpAppCompatibility compatibility{};
  const XpAppPlatform platform{&resources, &runtime, &epub};
  std::puts("call xp_app_init");
  check(xp_app_init(&platform, &compatibility) == XP_APP_OK, "app init");
  XpAppEvent event{};
  event.kind = XP_APP_NAVIGATE;
  event.value.navigate.kind = XP_APP_BOOT;
  std::puts("call xp_app_event");
  xp_app_event(&event);
  // A continued run will drain a notification only after the loop returns.
  std::puts("call xp_app_loop");
  xp_app_loop();
  if (pending) {
    pending = false;
    XpAppRenderToken token{runtime.render_lock()};
    std::puts("call xp_app_render");
    xp_app_render(&token);
    runtime.render_unlock(token.lock);
  }
}
}  // namespace

extern "C" const char* const XP_BOOT_PRODUCT = CRUST_PRODUCT_NAME;
extern "C" const char* const XP_BOOT_VERSION = CROSSPOINT_VERSION;
extern "C" void logStartupActivity(bool crash, bool entering) {
  std::puts("call logStartupActivity");
  std::printf("activity %s %s\n", entering ? "enter" : "exit", crash ? "Crash" : "Boot");
}

extern "C" void protect_data();
int main(int argc, char** argv) {
  std::setbuf(stdout, nullptr);
  protect_data();
#include "callbacks.inc"
  check(argc == 2, "choose a probe");
  if (std::strcmp(argv[1], "setup-probe") == 0) setupProbe();
  if (std::strcmp(argv[1], "boot-probe") == 0) bootProbe();
  return 1;  // Neither probe should run beyond its named stop.
}

void logPrintf(const char* level, const char* origin, const char* format, ...) {
  std::printf("log %s %s ", level, origin);
  va_list args;
  va_start(args, format);
  std::vprintf(format, args);
  va_end(args);
}
