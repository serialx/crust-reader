// The renderer owns XpDisplaySource until finish (including deferred DTM1).
// xp-display owns the waveform and request state. Rust owns all GPIO and SPI.
#include <HalDisplay.h>
#include "Console.h"
#if FREEINK_DEVICE_X4PRO || FREEINK_DEVICE_X4CLASSIC
#include "../../freeink-sdk/libs/display/FreeInkDisplay/src/driver/UltraChipText.h"
#endif

extern "C" uint32_t board_panel(uint32_t, const uint8_t*, size_t, uint32_t);
#if FREEINK_BAND_ONLY
extern "C" bool freeink_x3_reverse_columns(void*, const uint8_t* data, size_t n, uint8_t first, uint8_t columns) {
  return board_panel(4, data, n, first | (uint32_t(columns) << 8)) != 0;
}
extern "C" bool freeink_x3_reverse_band(void* ctx, const uint8_t* data, size_t n) {
  return freeink_x3_reverse_columns(ctx, data, n, 0, 99);
}
extern "C" void freeink_x3_abandon_band() { display.abandonResidentText(); }
#endif
extern "C" bool xp_native_uc8179_resident_bands() {
  return BoardConfig::usesUltraChipX4BandPath() && display.getController() == HalDisplay::Controller::UC8179;
}
extern "C" bool xp_native_x4_resident_bands() { return BoardConfig::usesX4BandPath(); }

namespace {
void beginTx(void*) { board_panel(0, nullptr, 0, 0); }
void endTx(void*) { board_panel(1, nullptr, 0, 0); }
void command(void*, uint8_t byte) { board_panel(2, &byte, 1, 0); }
void span(void*, const uint8_t* data, uint16_t n) { board_panel(3, data, n, 0); }
void byteTx(void* p, uint8_t data) { span(p, &data, 1); }
void sendCmd(void* p, uint8_t byte) { beginTx(p); command(p, byte); endTx(p); }
void sendData(void* p, const uint8_t* data, uint16_t n) { beginTx(p); span(p, data, n); endTx(p); }
void sendPair(void* p, uint8_t cmd, const uint8_t* data, uint16_t n) {
  beginTx(p); command(p, cmd); span(p, data, n); endTx(p);
}
void resetLevel(void*, uint8_t high) { board_panel(5, nullptr, 0, high); }
void reset(void* p, uint16_t extra) {
#if FREEINK_DEVICE_ONEPAGE
  // RESET also supplies the mounted card. EpdBus.cpp:241-251.
  resetLevel(p, 1);
  return;
#endif
  resetLevel(p, 1); board_delay(10);
  resetLevel(p, 0); board_delay(10);
  resetLevel(p, 1); board_delay(10 + extra);
}
uint32_t plane(void* p, uint8_t cmd, const uint8_t* bytes, uint32_t n, uint16_t stride, uint8_t dir, uint8_t transform) {
  if (!n || !stride || !bytes || n % stride) return XP_DISPLAY_INVALID;
  if (dir > XP_DISPLAY_ROWS_REVERSE || transform != XP_DISPLAY_BYTES_IDENTITY) return XP_DISPLAY_UNSUPPORTED;
  sendCmd(p, cmd);
  beginTx(p);
#if FREEINK_BAND_ONLY
  if (dir == XP_DISPLAY_ROWS_REVERSE && stride == 99) {
    freeink_x3_reverse_band(p, bytes, n);
  } else
#endif
  {
    for (size_t i = 0; i < n; i += stride) span(p, bytes + (dir ? n - stride - i : i), stride);
  }
  endTx(p);
  return XP_DISPLAY_OK;
}
#if !FREEINK_BAND_ONLY
extern bool packedPanel;
#endif
void waitPanel(unsigned op, unsigned tag, unsigned polarity = 2) {
  const auto start = board_millis();
#if FREEINK_BAND_ONLY
  const auto argument = 30000u;
#else
  if (op == 8) {
    const auto controller = display.getController();
    if (controller == HalDisplay::Controller::UC8179 || controller == HalDisplay::Controller::UC8279)
      polarity = 3;
    else if (packedPanel || BoardConfig::isEegoA4())
      polarity = BoardConfig::isSticky() ? 4 : 1;
    else
      polarity = 0;
  }
  const auto argument = polarity | (tag << 8);
#endif
  if (!board_panel(op, nullptr, 0, argument)) {
    LOG_ERR("EPD", "Panel wait timed out (tag %u)", tag);
    return;
  }
  // The USB and emulator tools both observe these controller milestones.
  const char* name = tag == XP_DISPLAY_TAG_X3_DRF ? "X3_DRF" :
                     tag == XP_DISPLAY_TAG_X3_PON ? "X3_PON" :
                     tag == XP_DISPLAY_TAG_X3_POF ? "X3_POF" :
                     tag == XP_DISPLAY_TAG_UC8279_X3_DRF ? "8279_DRF" :
                     tag == XP_DISPLAY_TAG_UC8279_X3_PON ? "8279_PON" :
                     tag == XP_DISPLAY_TAG_UC8279_X3_POF ? "8279_POF" : nullptr;
  if (name) LOG_DBG("EPD", "Wait complete:  %s (%u ms)", name, unsigned(board_millis() - start));
}
const XpDisplayBus bus{
    XP_DISPLAY_BUS_VERSION, sizeof(XpDisplayBus), nullptr, sendCmd,
    [](void* p, uint8_t b) { sendData(p, &b, 1); }, sendData, sendPair,
    beginTx, command, byteTx, span, endTx, reset, resetLevel,
    [](void*) -> uint8_t { return board_panel(6, nullptr, 0, 0); },
    [](void*, uint32_t polarity, uint32_t tag) { waitPanel(7, tag, polarity); },
    [](void*, uint32_t tag) { waitPanel(8, tag); },
    [](void*, uint32_t ms) { board_delay(ms); },
    [](void*, uint32_t us) { board_panel(9, nullptr, 0, us); },
    [](void*) { return board_millis(); },
    [](void*, uint32_t, uint32_t) -> uint32_t { return 0; },
    nullptr, plane};
alignas(XP_DISPLAY_STATE_ALIGN) uint8_t state[FREEINK_DEVICE_PAPERMONO ? size_t(XP_DISPLAY_PAPER_MONO_STATE_BYTES) : size_t(XP_DISPLAY_STATE_BYTES)];
#if !FREEINK_BAND_ONLY
#include "Buffered.inc"
#endif
XpDisplaySource* source;
Panel::DeferredBaseline* baseline;
bool pending, inverted, dirty;
bool residentOp(uint32_t op, uint32_t mode) {
  switch (op) {
    case XP_DISPLAY_OP_DISPLAY:
    case XP_DISPLAY_OP_DISPLAY_START:
    case XP_DISPLAY_OP_DISPLAY_FINISH:
    case XP_DISPLAY_OP_GRAY_BASE:
    case XP_DISPLAY_OP_GRAY_BASE_START:
    case XP_DISPLAY_OP_GRAY_LSB:
    case XP_DISPLAY_OP_GRAY_MSB:
    case XP_DISPLAY_OP_GRAY_CLEANUP: return true;
    case XP_DISPLAY_OP_GRAY_BEGIN: return mode <= 1;
    case XP_DISPLAY_OP_DISPLAY_WINDOW: return display.getController() != HalDisplay::Controller::UC8253;
    default: return false;
  }
}
uint32_t execute(XpDisplayRequest r) {
  uint32_t result = 0, status;
#if !FREEINK_BAND_ONLY
  if (!r.data && (residentOp(r.operation, r.mode) || r.operation == XP_DISPLAY_OP_GRAY_DISPLAY ||
                  r.operation == XP_DISPLAY_OP_DISPLAY_WINDOW || r.operation == XP_DISPLAY_OP_GRAY_BEGIN ||
                  r.operation == XP_DISPLAY_OP_SEED_PREVIOUS)) {
    r.data = pixels;
    r.data_len = display.getBufferSize();
  }
  const bool invert = inverted && r.data == pixels;
  if (invert) invertPixels();
#endif
#if FREEINK_BAND_ONLY
  if (source && residentOp(r.operation, r.mode)) {
    r.flags |= XP_DISPLAY_FLAG_RESIDENT_SOURCE;
    status = xp_display_execute_source(state, &bus, &r, source, &result);
  } else
#endif
  {
    status = xp_display_execute(state, &bus, &r, &result);
  }
#if !FREEINK_BAND_ONLY
  if (invert) invertPixels();
#endif
  if (status != XP_DISPLAY_OK) LOG_ERR("EPD", "Operation %u failed (%u)", unsigned(r.operation), unsigned(status));
  return result;
}
uint32_t run(uint32_t op, uint32_t mode = 0, bool off = false, uint32_t arg = 0) {
  return execute({sizeof(XpDisplayRequest), op, mode, unsigned(off), arg});
}
void finish(XpDisplaySource* replacement = nullptr, bool cleanup = false) {
  if (!pending) return;
  auto* owner = std::exchange(baseline, nullptr);
  if (owner) {
    source = replacement ? replacement : reinterpret_cast<XpDisplaySource*>(owner->transfer);
    owner->transfer = nullptr;
  }
  run(XP_DISPLAY_OP_DISPLAY_FINISH);
  if (cleanup) run(XP_DISPLAY_OP_GRAY_CLEANUP);
  pending = false;
  if (owner) {
    source = nullptr;
    owner->release(owner);
  }
}
void resync(HalDisplay::RefreshMode mode, uint32_t passes = 1) {
  if (mode == HalDisplay::HALF_REFRESH && BoardConfig::ACTIVE.board == BoardConfig::Board::XteinkX3) run(XP_DISPLAY_OP_RESYNC, 0, false, passes);
}
}
HalDisplay display;
HalDisplay::HalDisplay() = default;
HalDisplay::~HalDisplay() = default;
HalDisplay::Controller HalDisplay::getController() const { return BoardConfig::ACTIVE.displayController; }
uint16_t HalDisplay::getDisplayWidth() const { return BoardConfig::ACTIVE.displayWidth; }
uint16_t HalDisplay::getDisplayHeight() const { return BoardConfig::ACTIVE.displayHeight; }
uint16_t HalDisplay::getDisplayWidthBytes() const { return (getDisplayWidth() + 7) / 8; }
uint32_t HalDisplay::getBufferSize() const { return getDisplayWidthBytes() * getDisplayHeight(); }
void HalDisplay::begin(bool seamless) {
#if FREEINK_BAND_ONLY
  const uint32_t kind = getController() == Controller::UC8253 ? XP_DISPLAY_UC8253_X3 :
                        getController() == Controller::UC8279 ? XP_DISPLAY_UC8279_X3 : XP_DISPLAY_SSD1677;
  const XpDisplayConfig config{XP_DISPLAY_ABI_VERSION, sizeof(XpDisplayConfig), kind, 0,
                               getDisplayWidth(), getDisplayHeight(), 0, nullptr, 0};
  if (xp_display_init_v2(state, sizeof(state), &config, nullptr) != XP_DISPLAY_OK) abort();
  run(XP_DISPLAY_OP_BEGIN);
#else
  beginBuffered();
  run(XP_DISPLAY_OP_BEGIN, 0, false, BoardConfig::isX4Pro() || BoardConfig::isX4Classic());
#if FREEINK_DEVICE_X4PRO || FREEINK_DEVICE_X4CLASSIC || FREEINK_DEVICE_EEGO_A4
  if (usesHistory()) run(XP_DISPLAY_OP_SET_VCOM, 0, false, board_vcom(0, 0));
#endif
#endif
  run(seamless ? XP_DISPLAY_OP_SKIP_INITIAL_RESYNC : XP_DISPLAY_OP_RESYNC);
}
#if FREEINK_BAND_ONLY
bool HalDisplay::setResidentTextSource(XpDisplaySource* value, bool replace) {
  if (!value && baseline) return true;
  finish(replace ? value : nullptr);
  source = value;
  return true;
}
void Panel::swapIdleResidentSource(freeink::X3BandTransfer*& value) {
  auto* parked = reinterpret_cast<freeink::X3BandTransfer*>(source);
  source = reinterpret_cast<XpDisplaySource*>(value);
  value = parked;
}
bool HalDisplay::deferResidentBaseline(DeferredBaseline* value) {
  if (!source || !pending || baseline || !value) return false;
  swapIdleResidentSource(value->transfer);
  baseline = value;
  return true;
}
void HalDisplay::abandonResidentText() { xp_display_abort(state); }
bool Panel::hasResidentBaseline() const { return source || baseline; }
Panel::DeferredBaseline* Panel::pendingResidentBaseline() const { return baseline; }
#else
bool HalDisplay::usesBandPath() const { return false; }
uint8_t* HalDisplay::getFrameBuffer() const { return lent ? nullptr : pixels; }
uint8_t* HalDisplay::lendFrameBufferStorage(uint32_t* n) {
  if (lent || pending || !pixels || !n) return nullptr;
  lent = true;
  *n = getBufferSize();
  return pixels;
}
void HalDisplay::returnFrameBufferStorage() {
  if (lent) {
    lent = false;
    clearScreen();
  }
}
void HalDisplay::drawImage(const uint8_t* image, uint16_t x, uint16_t y, uint16_t w, uint16_t h, bool) const {
  if (!image || lent) return;
  const unsigned stride = (w + 7) / 8;
  for (unsigned row = 0; row < h && row + y < getDisplayHeight(); ++row) {
    for (unsigned col = 0; col < w && col + x < getDisplayWidth(); ++col) {
      const bool white = image[row * stride + col / 8] & (0x80 >> (col % 8));
      auto& out = pixels[(row + y) * getDisplayWidthBytes() + (col + x) / 8];
      const auto bit = 0x80 >> ((col + x) % 8);
      out = white ? out | bit : out & ~bit;
    }
  }
}
void HalDisplay::clearScreen(uint8_t color) const { memset(pixels, color, getBufferSize()); }
void HalDisplay::refreshDisplay(RefreshMode mode, bool off) { displayBuffer(mode, off); }
bool HalDisplay::supportsAsyncGrayscaleBase() const { return grayscaleCapabilities().asyncBase; }
void HalDisplay::copyGrayscaleBuffers(const uint8_t* lsb, const uint8_t* msb) {
  copyGrayscaleLsbBuffers(lsb);
  copyGrayscaleMsbBuffers(msb);
}
extern "C" bool board_probe_panel() { return identifyPanel(); }
#endif
const char* Panel::getControllerName() const {
#if !FREEINK_BAND_ONLY
  if (packedPanel) return "SSD2677";
  if (BoardConfig::isEegoA4()) return "UC8279C";
  if (display.getController() == HalDisplay::Controller::UC8179) return "UC8179";
#endif
  if (display.getController() == HalDisplay::Controller::UC8279) return "UC8279";
  return BoardConfig::ACTIVE.board == BoardConfig::Board::XteinkX3 ? "UC8253" : "SSD1677";
}
const char* Panel::getPanelName() const { return getControllerName(); }
void Panel::setReaderRefresh(bool enabled) {
  if (BoardConfig::ACTIVE.board == BoardConfig::Board::XteinkX4) run(XP_DISPLAY_OP_READER_REFRESH, 0, false, enabled);
}
void Panel::setOverlayFullTone(bool enabled) { run(XP_DISPLAY_OP_OVERLAY_FULL_TONE, 0, false, enabled); }
#if FREEINK_DEVICE_X4PRO || FREEINK_DEVICE_X4CLASSIC || FREEINK_DEVICE_EEGO_A4
// RustPanelDriver.cpp:920-959. Keep the active voltage on failed
// calibration and commit all three newest-first bytes in one operation.
void Panel::refreshVcom() {
  if (!usesHistory()) return;
  if (!BoardConfig::isEegoA4()) run(XP_DISPLAY_OP_SET_VCOM, 0, false, board_vcom(0, 0));
  if (run(XP_DISPLAY_OP_REFRESH_VCOM) & XP_DISPLAY_RESULT_COMMITTED)
    run(XP_DISPLAY_OP_SET_VCOM, 1, false, board_vcom(1, 0));
}
#if FREEINK_DEVICE_EEGO_A4
uint8_t Panel::calibrateVcom() {
  uint32_t readings = 0;
  for (int i = 2; i >= 0; --i) {
    if (!(run(XP_DISPLAY_OP_REFRESH_VCOM) & XP_DISPLAY_RESULT_COMMITTED)) break;
    const auto value = board_vcom(2, 0);
    if (!value) break;
    readings |= value << (8 * i);
  }
  const auto valid = (readings & 255) ? board_vcom(3, readings) : 0;
  run(XP_DISPLAY_OP_SET_VCOM, valid ? 0 : 2, false, valid);
  return valid;
}
#endif
#else
void Panel::refreshVcom() { run(XP_DISPLAY_OP_REFRESH_VCOM); }
#endif
#if FREEINK_DEVICE_PICCO
bool Panel::displayRetainedGrayscaleOverlay(uint16_t x, uint16_t y, uint16_t w, uint16_t h, bool restore) {
  if (inverted || !pixels || !w || !h || x + w > display.getDisplayWidth() || y + h > display.getDisplayHeight())
    return false;
  finish();
  return execute({sizeof(XpDisplayRequest), XP_DISPLAY_OP_SSD_OVERLAY, 0, 0, 0,
                  x, y, w, h, restore ? nullptr : pixels, restore ? 0 : display.getBufferSize()}) != 0;
}
#endif
void Panel::imageGrayLevels(uint8_t* levels) const {
  for (int i = 0; i < 4; ++i) levels[i] = i * 85;
#if !FREEINK_BAND_ONLY
  if (BoardConfig::isX4Pro() && display.getController() == HalDisplay::Controller::SSD1677) {
    levels[1] = 89;
    levels[2] = 204;
  }
  if (BoardConfig::isPicco() && packedPanel) {
    levels[1] = 92;
    levels[2] = 199;
  }
#endif
}
void HalDisplay::deepSleep() { finish(); run(XP_DISPLAY_OP_SLEEP); }
void Panel::controllerIdle() { finish(); run(XP_DISPLAY_OP_IDLE); }
void HalDisplay::setInverted(bool value) {
  if (value == inverted) return;
  finish();
  dirty = true;
  inverted = value;
  run(XP_DISPLAY_OP_BACKGROUND, 0, false, value);
}
bool HalDisplay::isInverted() const { return inverted; }
void HalDisplay::displayBuffer(RefreshMode mode, bool off) {
  finish();
  resync(mode);
  if (dirty && mode == FAST_REFRESH) mode = HALF_REFRESH;
  console.printf("[EPD] displayBuffer mode=%u off=%u\n", unsigned(mode), unsigned(off));
  run(XP_DISPLAY_OP_DISPLAY, mode, off);
  dirty = false;
}
void HalDisplay::displayBufferAsync(RefreshMode mode) {
  if (!supportsAsyncRefresh()) return displayBuffer(mode);
  finish();
  resync(mode);
  if (dirty && mode == FAST_REFRESH) mode = HALF_REFRESH;
  console.printf("[EPD] displayBuffer mode=%u off=0\n", unsigned(mode));
  pending = run(XP_DISPLAY_OP_DISPLAY_START, mode) & XP_DISPLAY_RESULT_ASYNC;
  dirty = false;
}
void HalDisplay::waitRefreshComplete() { finish(); }
bool HalDisplay::supportsAsyncRefresh() const {
  return !inverted && !dirty && (xp_display_capabilities(state, 0) & XP_DISPLAY_CAP_ASYNC_DISPLAY);
}
void HalDisplay::displayWindow(uint16_t x, uint16_t y, uint16_t w, uint16_t h, bool off) {
  finish();
  console.printf("[EPD] displayWindow %u,%u %ux%u\n", x, y, w, h);
  execute({sizeof(XpDisplayRequest), XP_DISPLAY_OP_DISPLAY_WINDOW, 0, unsigned(off), 0, x, y, w, h});
}
HalDisplay::GrayscaleCapabilities HalDisplay::grayscaleCapabilities(GrayscaleMode mode) const {
  // Neither Xteink panel can overlay gray masks in inverted mode. In
  // particular a quick wake must not follow the saved B/W plane with gray.
  if (inverted) return {};
  const auto bits = xp_display_capabilities(state, uint32_t(mode));
  return {bits & XP_DISPLAY_CAP_ABSOLUTE ? GrayscaleEncoding::AbsolutePlanes :
          bits & XP_DISPLAY_CAP_OVERLAY ? GrayscaleEncoding::OverlayMasks : GrayscaleEncoding::Unsupported,
          bits & XP_DISPLAY_CAP_COMBINED ? GrayscaleBase::Combined : GrayscaleBase::Separate,
          bool(bits & XP_DISPLAY_CAP_STRIPS), !dirty && bool(bits & XP_DISPLAY_CAP_ASYNC_BASE),
          bool(bits & XP_DISPLAY_CAP_BUSY_STAGING)};
}
void HalDisplay::preconditionGrayscale() {
  preconditionGrayscale(0, 0, getDisplayWidth(), getDisplayHeight());
}
void HalDisplay::preconditionGrayscale(uint16_t x, uint16_t y, uint16_t w, uint16_t h) {
  if (inverted) return;
  finish();
  execute({sizeof(XpDisplayRequest), XP_DISPLAY_OP_GRAY_PRECONDITION, 0, 0, 0, x, y, w, h});
}
void HalDisplay::displayGrayscaleBase(RefreshMode mode, bool off) {
  // Reader text also uses this overload when the overlay is unavailable.
  // The controller needs the ordinary B/W waveform in that case.
  if (inverted || dirty) return displayBuffer(mode, off);
  finish();
  resync(mode);
  run(XP_DISPLAY_OP_GRAY_BASE, mode, off);
}
bool HalDisplay::displayGrayscaleBase(GrayscaleMode mode, RefreshMode fallback, bool off) {
  if (!grayscaleCapabilities(mode).supported()) return false;
  finish();
  resync(fallback, 0);
  if (dirty && fallback == FAST_REFRESH &&
      (mode == GrayscaleMode::Overlay || grayscaleCapabilities(mode).base == GrayscaleBase::Separate)) {
    fallback = HALF_REFRESH;
  }
  run(XP_DISPLAY_OP_GRAY_BEGIN, uint32_t(mode), off, fallback);
  dirty = false;
  return true;
}
#if !FREEINK_BAND_ONLY
void HalDisplay::copyGrayscaleLsbBuffers(const uint8_t* bytes) {
  execute({sizeof(XpDisplayRequest), XP_DISPLAY_OP_GRAY_LSB, 0, 0, 0,
           0, 0, 0, 0, bytes, bytes ? getBufferSize() : 0});
}
void HalDisplay::copyGrayscaleMsbBuffers(const uint8_t* bytes) {
  execute({sizeof(XpDisplayRequest), XP_DISPLAY_OP_GRAY_MSB, 0, 0, 0,
           0, 0, 0, 0, bytes, bytes ? getBufferSize() : 0});
}
void HalDisplay::cleanupGrayscaleBuffers(const uint8_t* bytes) {
  finish(); execute({sizeof(XpDisplayRequest), XP_DISPLAY_OP_GRAY_CLEANUP, 0, 0, 0,
           0, 0, 0, 0, bytes, bytes ? getBufferSize() : 0});
}
#else
void HalDisplay::copyGrayscaleLsbBuffers(const uint8_t*) { run(XP_DISPLAY_OP_GRAY_LSB); }
void HalDisplay::copyGrayscaleMsbBuffers(const uint8_t*) { run(XP_DISPLAY_OP_GRAY_MSB); }
void HalDisplay::cleanupGrayscaleBuffers(const uint8_t* pixels) {
  // Dismissing the toolbar replays the pending page to both planes. Keep
  // the band source installed through cleanup, before releasing its owner.
  if (baseline && !inverted && !pixels && getController() == Controller::UC8253) {
    return finish(nullptr, true);
  }
  finish();
  run(XP_DISPLAY_OP_GRAY_CLEANUP);
}
#endif
void HalDisplay::displayGrayBuffer(bool off) { run(XP_DISPLAY_OP_GRAY_DISPLAY, 0, off); }
void HalDisplay::writeGrayscalePlaneStrip(bool lsb, const uint8_t* data, uint16_t y, uint16_t rows) {
  if (inverted) return;
  execute({sizeof(XpDisplayRequest), XP_DISPLAY_OP_GRAY_STRIP, unsigned(!lsb), 0, 0,
           0, y, getDisplayWidth(), rows, data, uint32_t(getDisplayWidthBytes()) * rows});
}
