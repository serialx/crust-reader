// Keep the controller's calls intact. test/reference/bus.rs owns D/C tagging,
// row order and chip-select boundaries for both host checks.
#include <xp_display.h>
#include <xp_hal.h>

#include <fstream>

#include "boot.h"

XpDisplayBus bus{};
namespace {
std::ofstream events;
alignas(XP_DISPLAY_STATE_ALIGN) uint8_t storage[XP_DISPLAY_STATE_BYTES];
bool x3;
void byte(char kind, uint8_t value) { events.put(kind).put(static_cast<char>(value)); }
void execute(uint32_t op, uint32_t arg = 0) {
  XpDisplayRequest request{};
  request.struct_size = sizeof(request);
  request.operation = op;
  request.arg = arg;
  uint32_t result{};
  call("xp_display_execute");
  check(xp_display_execute(storage, &bus, &request, &result) == XP_DISPLAY_OK, "controller request");
}
void begin() {
  check(x3, "panel selection");
  XpDisplayConfig config{XP_DISPLAY_ABI_VERSION, sizeof(XpDisplayConfig), XP_DISPLAY_UC8253_X3, 0, 792, 528};
  XpDisplayInitOptions options{XP_DISPLAY_INIT_OPTIONS_VERSION, sizeof(XpDisplayInitOptions), 1, nullptr};
  call("xp_display_init_v2");
  check(xp_display_init_v2(storage, sizeof(storage), &config, &options) == XP_DISPLAY_OK, "controller init");
  execute(XP_DISPLAY_OP_BACKGROUND, settings[Field::screenInverted] != 0);
  // The two empty GPIO selects precede the first controller operation on the bus.
  events << "gg";
  execute(XP_DISPLAY_OP_BEGIN);
}
uint32_t dispatch(void*, XpHalDisplayOp op, uint32_t refresh, bool, uint32_t) {
  call("display.dispatch");
  switch (op) {
    case XP_HAL_DISPLAY_X3:
      x3 = true;
      break;
    case XP_HAL_DISPLAY_BEGIN:
      begin();
      break;
    case XP_HAL_DISPLAY_WAKE:
      return wakeReason();
    case XP_HAL_DISPLAY_RESYNC:
      execute(XP_DISPLAY_OP_RESYNC, refresh);
      break;
    default:
      unserved("display.dispatch");
  }
  return 0;
}
}  // namespace

void displayBegin(const char* path) {
  events.open(path, std::ios::binary);
  check(bool(events), "panel events");
  events.put('R');  // Machine reset, distinct from the later controller reset pulse.
  bus.abi_version = XP_DISPLAY_BUS_VERSION;
  bus.struct_size = sizeof(bus);
  bus.reset = [](void*, uint16_t ms) {
    call("bus.reset");
    check(ms == 50, "reset pulse");
    byte('r', ms);
  };
  bus.cmd = [](void*, uint8_t v) {
    call("bus.cmd");
    byte('c', v);
  };
  bus.data8 = [](void*, uint8_t v) {
    call("bus.data8");
    byte('d', v);
  };
  bus.txn_begin = [](void*) {
    call("bus.txn_begin");
    events.put('[');
  };
  bus.txn_write = [](void*, const uint8_t* p, uint16_t n) {
    call("bus.txn_write");
    byte('w', uint8_t(n));
    events.put(static_cast<char>(n >> 8));
    events.write(reinterpret_cast<const char*>(p), n);
  };
  bus.txn_end = [](void*) {
    call("bus.txn_end");
    events.put(']');
  };
  call("xp_hal_display_begin");
  xp_hal_display_begin(nullptr, dispatch, true, false);
  events.close();
  check(bool(events), "panel recording");
}
