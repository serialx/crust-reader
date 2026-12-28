// One X3 cold start through the synchronous Boot viewport request.
// All tables use the firmware headers. No app-test members are present.
#include <xp_display.h>

#include <atomic>
#include <cstdarg>
#include <cstdio>
#include <cstdlib>
#include <cstring>

#include "BleRust.h"
#include "Branding.h"
#include "boot.h"
#include "xp_epub_session.h"

extern "C" [[noreturn]] void unserved(const char* name) {
  std::printf("stop %s\n", name);
  std::exit(86);
}

extern "C" void crust_sim_turn();
extern "C" void crust_sim_home_slot();
extern "C" void crust_sim_settings_slot();

extern XpDisplayBus bus;
extern XpHalDetectServices detection;
extern XpHalTiltServices imu;
void discoverFonts(XpLoadedFonts&, std::atomic<uint32_t>&);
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
XpLoadedFonts fonts{};
std::atomic<uint32_t> generation{};
XpAppRuntime runtime{};
XpAppResources resources{};
XpEpubLeaves epub{};
XpClippingPhysical clipping{};
const void* fontOwner = &fonts;

void boot(const char* samples, const char* image, const char* events, bool refuse) {
  std::puts("continuous X3 boot, no Home frame drawn");
  readCase(samples);
  call("xp_font_registry_init");
  xp_font_registry_init(&fonts, &generation, nullptr);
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
  resources.font_owner = &fontOwner;
  resources.language = []() -> uint8_t {
    std::puts("call resources.language");
    return language;
  };
  epub.clipping_physical = &clipping;
  XpAppCompatibility compatibility{};
  const XpAppPlatform platform{&resources, &runtime, &epub};
  std::puts("call xp_app_init");
  check(xp_app_init(&platform, &compatibility) == XP_APP_OK, "app init");
  discoverFonts(fonts, generation);
  XpAppEvent event{};
  event.kind = XP_APP_NAVIGATE;
  event.value.navigate.kind = XP_APP_BOOT;
  std::puts("call xp_app_event");
  xp_app_event(&event);
  crust_sim_turn();
}
}  // namespace

extern "C" const char* const XP_BOOT_PRODUCT = CRUST_PRODUCT_NAME;
extern "C" const char* const XP_BOOT_VERSION = CROSSPOINT_VERSION;
extern "C" void protect_data();
int main(int argc, char** argv) {
  std::setbuf(stdout, nullptr);
  protect_data();
#include "callbacks.inc"
  check(argc == 2 || argc == 5, "boot case, image and events");
  if (std::strcmp(argv[1], "home-slot-test") == 0) crust_sim_home_slot();
  if (std::strcmp(argv[1], "settings-slot-test") == 0) crust_sim_settings_slot();
  if (argc == 5) boot(argv[2], argv[3], argv[4], std::strcmp(argv[1], "refuse") == 0);
  return 1;  // Boot must stop at the first drawing call.
}

void logPrintf(const char* level, const char* origin, const char* format, ...) {
  std::printf("log %s %s ", level, origin);
  va_list args;
  va_start(args, format);
  std::vprintf(format, args);
  va_end(args);
}
