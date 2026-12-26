// Compare the original status callback with the Rust sampler on the same sensors.
#include <xp_epub_session.h>

#include <cassert>
#include <cstring>

namespace {
unsigned trace;
unsigned settings;
int screen;
auto* target = &screen;
uint8_t BookmarkStatusIcon[5];
void captureStatusLayout(int, XpEpubStatusFacts* out, const uint8_t*) {
  trace = trace * 10 + 1;
  *out = {};
  out->clock_mode = settings & 1;
  out->clock_available = (settings >> 1) & 1;
  out->clock_12h = (settings >> 2) & 1;
  out->show_battery = (settings >> 3) & 1;
}
struct Clock {
  bool formatTime(char* p, size_t len, bool twelve) {
    assert(len == 9);
    trace = trace * 10 + 2;
    p[0] = twelve ? '1' : '2';
    return settings & 16;
  }
} halClock;
struct Battery {
  uint16_t getBatteryPercentage() {
    trace = trace * 10 + 3;
    return 88;
  }
} powerManager;
struct Pins {
  bool isUsbConnected() {
    trace = trace * 10 + 4;
    return settings & 32;
  }
} gpio;
auto parent =
#include "status_parent.inc"
    ;
}  // namespace

extern "C" bool xp_reader_format_clock(uint8_t* p, bool twelve) {
  return halClock.formatTime(reinterpret_cast<char*>(p), 9, twelve);
}
extern "C" uint16_t xp_reader_battery() { return powerManager.getBatteryPercentage(); }
extern "C" bool xp_reader_charging() { return gpio.isUsbConnected(); }
extern "C" void layout(XpEpubStatusFacts* out, uint8_t) { captureStatusLayout(screen, out, nullptr); }
extern "C" void sample(XpEpubStatusFacts*, uint8_t);

extern "C" void definition_status(XpEpubStatusFacts*);

int main() {
  unsigned detected = 0;
  for (settings = 0; settings < 64; ++settings) {
    XpEpubStatusFacts header{};
    header.clock_mode = header.clock_available = settings & 1;
    header.clock_12h = (settings >> 2) & 1;
    header.show_battery = 1;
    auto original = header;
    trace = 0;
    parent(&original, XP_EPUB_STATUS_XTC_COMMIT);
    auto expectedOrder = trace;
    trace = 0;
    definition_status(&header);
    assert(trace == expectedOrder && trace == (header.clock_mode ? 342 : 34));
    assert(header.battery_percent == original.battery_percent && header.charging == original.charging);
    assert(!memcmp(header.clock, original.clock, sizeof(header.clock)));

    for (uint8_t phase = 0; phase <= XP_EPUB_STATUS_XTC_COMMIT; ++phase) {
      XpEpubStatusFacts expected{};
      layout(&expected, 0);
      expected.clock_valid = 9;
      expected.battery_percent = 77;
      auto actual = expected;
      auto fault = expected;
      trace = 0;
      parent(&expected, phase);
      auto order = trace;
      trace = 0;
      sample(&actual, phase);
      assert(order == trace);
      assert(expected.clock_valid == actual.clock_valid && expected.charging == actual.charging);
      assert(expected.battery_percent == actual.battery_percent);
      assert(!memcmp(expected.clock, actual.clock, sizeof(actual.clock)));
      if (phase == XP_EPUB_STATUS_XTC_COMMIT) {
        trace = 0;
        sample(&fault, XP_EPUB_STATUS_COMMIT);
        detected += trace != order;
      }
    }
  }
  assert(detected == 8);
}
