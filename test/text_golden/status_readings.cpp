// Compare the original status callback with the Rust sampler on the same sensors.
#include <xp_epub_session.h>

#include <cassert>
#include <cstring>
#include <string>

namespace {
unsigned trace;
std::string events;
uint8_t refusal;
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
    events += 'C';
    trace = trace * 10 + 2;
    p[0] = twelve ? '1' : '2';
    return settings & 16;
  }
} halClock;
struct Battery {
  uint16_t getBatteryPercentage() {
    events += 'B';
    trace = trace * 10 + 3;
    return 88;
  }
} powerManager;
struct Pins {
  bool isUsbConnected() {
    events += 'U';
    trace = trace * 10 + 4;
    return settings & 32;
  }
} gpio;
auto parent =
#include "status_parent.inc"
    ;
}  // namespace

#include "reader_hal.inc"

extern "C" bool event(uint8_t step) {
  events += step;
  return step != refusal;
}
extern "C" bool definition_page(bool clock);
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

  // Measure, Back hit, finish pixels, raster, install, battery, USB,
  // optional clock, second raster, scene, refresh and detach.
  for (const auto& [fault, prefix] :
       {std::pair{'M', "MH"}, {'P', "MHP"}, {'R', "MHPR"}, {'I', "MHPRI"}, {'-', "MHPRIBU"}}) {
    for (bool clock : {false, true}) {
      refusal = fault;
      events.clear();
      const bool ok = fault == '-';
      assert(definition_page(clock) == ok);
      const auto suffix = !ok ? "" : clock ? "CRSFD" : "RSFD";
      assert(events == std::string(prefix) + suffix);
    }
  }
}
