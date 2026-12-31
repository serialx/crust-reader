// Keep the controller's calls intact. test/reference/bus.rs owns D/C tagging,
// row order and chip-select boundaries for both host checks.
#include <../src/driver/PanelDriver.h>
#include <EInkDisplay.h>
#include <../src/driver/RustPanelDriver.h>
#include <../src/bus/X3BandTransfer.h>
#include <xp_display.h>
#include <xp_hal.h>

#include <fstream>
#include <optional>

#include "boot.h"

XpDisplayBus bus{};
SourceTest sourceTest{};
void invalidateFonts();
namespace {
std::ofstream events;
std::string recording;
alignas(XP_DISPLAY_STATE_ALIGN) uint8_t storage[XP_DISPLAY_STATE_BYTES];
XpDisplaySource* source;
uint32_t clockMs;
unsigned refreshes;
std::optional<EInkDisplay::RefreshMode> grayFallback;
void byte(char kind, uint8_t value) { events.put(kind).put(static_cast<char>(value)); }
void submit(const XpDisplayRequest& request) {
  uint32_t result{};
  call("xp_display_execute");
  check(xp_display_execute(storage, &bus, &request, &result) == XP_DISPLAY_OK, "controller request");
}
void execute(uint32_t op, uint32_t arg = 0) {
  XpDisplayRequest request{};
  request.struct_size = sizeof(request);
  request.operation = op;
  request.arg = arg;
  submit(request);
}
}  // namespace
void EInkDisplay::begin() {
  call("display.dispatch");
  XpDisplayConfig config{XP_DISPLAY_ABI_VERSION, sizeof(XpDisplayConfig), XP_DISPLAY_UC8253_X3, 0, 792, 528};
  XpDisplayInitOptions options{XP_DISPLAY_INIT_OPTIONS_VERSION, sizeof(XpDisplayInitOptions), 1, nullptr};
  call("xp_display_init_v2");
  check(xp_display_init_v2(storage, sizeof(storage), &config, &options) == XP_DISPLAY_OK, "controller init");
  FreeInkDisplay::begin();
}
// A direct grayscale scene is withdrawn before sleep. Replay its absolute
// planes while the source and its borrowed background are still installed.
static void observePlanes() {
  check(source && source->struct_size == sizeof(XpDisplayPlaneSource), "direct gray source");
  const auto paint = reinterpret_cast<XpDisplayPlaneSource*>(source)->paint_plane;
  check(paint && source->width == 792 && source->rows == 80 && source->capacity >= 99 * 80, "direct gray rows");
  const auto path = recording + ".replay." + std::to_string(refreshes);
  for (uint8_t plane : {1, 2}) {
    std::ofstream out(plane == 1 ? path + ".lsb" : path, std::ios::binary);
    for (int y = 0; y < 528; y += 80) {
      int rows = std::min(80, 528 - y);
      check(paint(source->ctx, source->scratch, y, rows, plane) == 0, "direct gray replay");
      out.write(reinterpret_cast<const char*>(source->scratch), 99 * rows);
    }
    out.close();
    check(bool(out), "direct gray replay file");
  }
  std::printf("observed %u 1 0\n", refreshes);
}
namespace freeink {
class Recorder final : public PanelDriver {
 public:
  const char* controllerName() const override { return "UC8253"; }
  bool usesExternalBus() const override { return true; }
  uint32_t spiHz() const override { unserved("spiHz"); }
  BusyPolarity busyPolarity() const override { return BusyPolarity::X3TwoPhase; }
  PanelGeometry geometry() const override { return {792, 528, 99, 52272}; }
  void deepSleep(EpdBus&) override { execute(XP_DISPLAY_OP_SLEEP); }
  void setBackgroundHint(bool dark) override { execute(XP_DISPLAY_OP_BACKGROUND, dark); }
  void display(EpdBus&, const uint8_t*, const uint8_t*, RefreshMode, bool) override;
  // Mirror RustPanelDriver requests on the recording bus. The shipping
  // controller owns the waveform, windows, strip order and cleanup.
  void beginGrayscale(EpdBus&, const uint8_t*, GrayscaleMode mode, RefreshMode fallback, bool off) override {
    if (mode == GrayscaleMode::Absolute) unserved("gray base mode");
    if (mode == GrayscaleMode::Direct) {
      XpDisplayRequest request{};
      request.struct_size = sizeof(request);
      request.operation = XP_DISPLAY_OP_GRAY_BEGIN;
      request.mode = static_cast<uint32_t>(mode);
      request.arg = static_cast<uint32_t>(fallback);
      request.flags = off;
      return submit(request);
    }
    resident(XP_DISPLAY_OP_GRAY_BEGIN, static_cast<uint32_t>(mode), off, static_cast<uint32_t>(fallback));
  }
  void preconditionGrayscale(EpdBus&, uint16_t x, uint16_t y, uint16_t w, uint16_t h) override {
    XpDisplayRequest request{};
    request.struct_size = sizeof(request);
    request.operation = XP_DISPLAY_OP_GRAY_PRECONDITION;
    request.x = x;
    request.y = y;
    request.width = w;
    request.height = h;
    submit(request);
  }
  GrayscaleCapabilities grayscaleCapabilities(GrayscaleMode mode) const override {
    const auto caps = xp_display_capabilities(storage, static_cast<uint32_t>(mode));
    return {caps & XP_DISPLAY_CAP_ABSOLUTE  ? GrayscaleEncoding::AbsolutePlanes
            : caps & XP_DISPLAY_CAP_OVERLAY ? GrayscaleEncoding::OverlayMasks
                                            : GrayscaleEncoding::Unsupported,
            caps & XP_DISPLAY_CAP_COMBINED ? GrayscaleBase::Combined : GrayscaleBase::Separate,
            bool(caps & XP_DISPLAY_CAP_STRIPS), bool(caps & XP_DISPLAY_CAP_ASYNC_BASE),
            bool(caps & XP_DISPLAY_CAP_BUSY_STAGING)};
  }
  void writeGrayscalePlaneStrip(EpdBus&, GrayPlane plane, const uint8_t* rows, uint16_t y, uint16_t count) override {
    XpDisplayRequest request{};
    request.struct_size = sizeof(request);
    request.operation = XP_DISPLAY_OP_GRAY_STRIP;
    request.data = rows;
    request.data_len = count * geometry().widthBytes;
    request.y = y;
    request.height = count;
    request.mode = static_cast<uint32_t>(plane);
    submit(request);
  }
  void copyGrayscaleLsb(EpdBus&, const uint8_t*) override { resident(XP_DISPLAY_OP_GRAY_LSB); }
  void copyGrayscaleMsb(EpdBus&, const uint8_t*) override { resident(XP_DISPLAY_OP_GRAY_MSB); }
  void cleanupGrayscaleBuffers(EpdBus&, const uint8_t*) override { resident(XP_DISPLAY_OP_GRAY_CLEANUP); }
  void displayGray(EpdBus&, const uint8_t*, bool off, const unsigned char* lut, bool factory) override {
    if (off || lut) unserved("gray flags");
    std::puts("request 3");
    XpDisplayRequest request{};
    request.struct_size = sizeof(request);
    request.operation = XP_DISPLAY_OP_GRAY_DISPLAY;
    request.flags = factory ? XP_DISPLAY_FLAG_FACTORY : 0;
    submit(request);
    if (factory && std::getenv("CRUST_SIM_REPLAY")) observePlanes();
    events.flush();
  }
  void resident(uint32_t operation, uint32_t mode = 0, bool off = false, uint32_t arg = 0);
  void begin(EpdBus&) override {
    // The two empty GPIO selects precede the first controller operation on the bus.
    events << "gg";
    execute(XP_DISPLAY_OP_BEGIN);
  }
};
PanelDriver& uc8253X3Driver() {
  static Recorder recorder;
  return recorder;
}
}  // namespace freeink
void EInkDisplay::requestResync(uint8_t count) {
  call("display.dispatch");
  execute(XP_DISPLAY_OP_RESYNC, count);
}
bool EInkDisplay::hasResidentBaseline() const { return source != nullptr; }
bool EInkDisplay::setResidentTextSource(XpDisplaySource* next, bool replace) {
  // A replacement with no deferred baseline is an ordinary install
  // (FreeInkDisplay::setResidentTextSource). The recorder is synchronous.
  if (replace && pendingResidentBaseline()) unserved("baseline");
  if (next && source) return false;
  static unsigned installs;
  if (next && ++installs == 2) {
    if (sourceTest == SourceTest::Refuse) {
      std::puts("source declined");
      return false;
    }
    if (sourceTest == SourceTest::Stale) invalidateFonts();
  }
  if (next) {
    auto* transfer = new freeink::X3BandTransfer(next);
    swapIdleResidentSource(transfer);
  } else if (source) {
    freeink::X3BandTransfer* transfer = nullptr;
    swapIdleResidentSource(transfer);
    delete transfer;
  }
  return true;
}
void EInkDisplay::displayBuffer(RefreshMode mode, bool off) {
  call("display.dispatch");
  std::printf("request %u\n", unsigned(mode));
  FreeInkDisplay::displayBuffer(mode, off);
}
void EInkDisplay::displayGrayscaleBase(RefreshMode mode, bool off) {
  // The SDK can fall back to its own nonvirtual displayBuffer. Keep the
  // requested mode before inversion can promote a fast refresh to half.
  check(!grayFallback, "nested gray base");
  grayFallback = mode;
  FreeInkDisplay::displayGrayscaleBase(mode, off);
  grayFallback.reset();
}
void freeink::Recorder::display(EpdBus&, const uint8_t*, const uint8_t*, freeink::RefreshMode mode, bool off) {
  if (grayFallback) std::printf("request %u\n", unsigned(*grayFallback));
  resident(XP_DISPLAY_OP_DISPLAY, static_cast<uint32_t>(mode), off);
}
void freeink::Recorder::resident(uint32_t operation, uint32_t mode, bool off, uint32_t arg) {
  check(source, "resident source");
  XpDisplayRequest request{};
  request.struct_size = sizeof(request);
  request.mode = mode;
  request.arg = arg;
  request.operation = operation;
  request.flags = XP_DISPLAY_FLAG_RESIDENT_SOURCE | (off ? XP_DISPLAY_FLAG_TURN_OFF : 0);
  uint32_t result{};
  call("xp_display_execute_source");
  check(xp_display_execute_source(storage, &bus, &request, source, &result) == XP_DISPLAY_OK, "refresh");
  if (endTick) events.flush();
}
static void block(const uint8_t* p, uint16_t n) {
  byte('w', uint8_t(n));
  events.put(static_cast<char>(n >> 8));
  events.write(reinterpret_cast<const char*>(p), n);
}
extern "C" bool freeink_x3_reverse_band(void*, const uint8_t* p, size_t n) {
  call(__func__);
  check(source && n <= source->capacity && n % 99 == 0, "X3 band");
  for (; n; n -= 99) block(p + n - 99, 99);
  return true;
}
extern "C" bool freeink_x3_reverse_columns(void*, const uint8_t* p, size_t n, uint8_t first, uint8_t columns) {
  call(__func__);
  check(source && n <= source->capacity && n % 99 == 0 && columns && first + columns <= 99, "X3 columns");
  for (; n; n -= 99) block(p + n - 99 + first, columns);
  return true;
}
unsigned panelRefreshes() { return refreshes; }
void displayBegin(const char* path) {
  recording = path;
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
    if (v == 0x12) ++refreshes;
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
    block(p, n);
  };
  bus.txn_end = [](void*) {
    call("bus.txn_end");
    events.put(']');
  };
  bus.cmd_data = [](void*, uint8_t command, const uint8_t* p, uint16_t n) {
    call("bus.cmd_data");
    byte('C', command);
    events.put(static_cast<char>(n)).put(static_cast<char>(n >> 8));
    events.write(reinterpret_cast<const char*>(p), n);
  };
  bus.plane = [](void*, uint8_t command, const uint8_t* data, uint32_t size, uint16_t stride, uint8_t direction,
                 uint8_t transform) -> uint32_t {
    call("bus.plane");
    if (!data || !size || stride != 99 || size % stride || direction != XP_DISPLAY_ROWS_REVERSE || transform)
      unserved("X3 plane");
    // Complete one synchronous transfer per strip, as seen at chip select.
    bus.cmd(nullptr, command);
    bus.txn_begin(nullptr);
    for (; size; size -= stride) block(data + size - stride, stride);
    bus.txn_end(nullptr);
    return XP_DISPLAY_OK;
  };
  bus.clock_ms = [](void*) {
    call("bus.clock_ms");
    return clockMs;
  };
  bus.delay_ms = [](void*, uint32_t ms) {
    call("bus.delay_ms");
    clockMs += ms;
  };
  bus.busy_level = [](void*) -> uint8_t {
    call("bus.busy_level");
    static unsigned i;
    check(i < sample.busy.size(), "busy read");
    return sample.busy[i++];
  };
  bus.busy_wait = [](void*, uint32_t, uint32_t) { call("bus.busy_wait"); };
  bus.refresh_wait = [](void*, uint32_t) { call("bus.refresh_wait"); };
}
void checkDetached() { check(!source, "detach"); }
void finishDisplay() {
  checkDetached();
  events.close();
  check(bool(events), "panel recording");
}
void EInkDisplay::setDisplayX3() {
  call("display.dispatch");
  FreeInkDisplay::setDisplayX3();
}

// The recording bus has no pending SPI transactions or DMA resources.
freeink::EpdBus::Transaction::~Transaction() { check(!_active && !_bus, "pending SPI"); }
void freeink::RustPanelDriver::swapIdleResidentSource(EpdBus& port, X3BandTransfer*& standby) {
  check(bool(port._textTransfer) != bool(standby), "park idle source");
  std::swap(port._textTransfer, standby);
  source = port._textTransfer ? port._textTransfer->source : nullptr;
}
