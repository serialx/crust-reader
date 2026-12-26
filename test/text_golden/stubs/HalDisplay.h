#pragma once
#include <array>
#include <cstdio>

#include "Arduino.h"
#ifndef TEST_DISPLAY_WIDTH
#define TEST_DISPLAY_WIDTH 800
#define TEST_DISPLAY_HEIGHT 480
#endif
#ifdef TEST_DISPLAY_CALLBACK
void testDisplayCallback();
#endif
#ifdef XP_HOME_BAND_TEST
#include <xp_display.h>
inline bool esp_ptr_in_drom(const void*) { return false; }
#endif
class HalDisplay {
 public:
  static constexpr uint16_t DISPLAY_WIDTH = TEST_DISPLAY_WIDTH, DISPLAY_HEIGHT = TEST_DISPLAY_HEIGHT,
                            DISPLAY_WIDTH_BYTES = TEST_DISPLAY_WIDTH / 8;
  static constexpr uint32_t BUFFER_SIZE = DISPLAY_WIDTH_BYTES * DISPLAY_HEIGHT;
  enum class Controller { UC8253, Other };
  Controller controller = Controller::UC8253;
  bool usesBandPath() const { return getController() == Controller::UC8253; }
  Controller getController() const { return controller; }
#ifdef XP_HOME_BAND_TEST
  XpDisplaySource* source = nullptr;
  bool refuseInstall = false;
  void (*onInstall)() = nullptr;
  bool setResidentTextSource(XpDisplaySource* pixels, bool = false) {
    if (pixels && refuseInstall) return false;
    source = pixels;
    if (pixels && onInstall) onInstall();
    return true;
  }
  [[noreturn]] void abandonResidentText() { std::abort(); }
#endif
  unsigned refreshes = 0;
  const uint8_t* expectedAtRefresh = nullptr;
  enum RefreshMode { FULL_REFRESH, HALF_REFRESH, FAST_REFRESH };
  enum class GrayscaleMode { Overlay, Absolute };
  enum class GrayscaleBase { Combined };
  struct GrayscaleCapabilities {
    bool asyncBase = false;
    bool stripUploads = false;
    GrayscaleBase base{};
  };
  std::array<uint8_t, BUFFER_SIZE> pixels{};
  uint8_t* getFrameBuffer() { return pixels.data(); }
#ifdef TEST_THEME_PROFILES
  uint8_t* capturedAtRefresh = nullptr;
  uint16_t profileWidth = DISPLAY_WIDTH, profileHeight = DISPLAY_HEIGHT;
  uint16_t getDisplayWidth() const { return profileWidth; }
  uint16_t getDisplayHeight() const { return profileHeight; }
  uint16_t getDisplayWidthBytes() const { return (profileWidth + 7) / 8; }
  uint32_t getBufferSize() const { return getDisplayWidthBytes() * profileHeight; }
#else
  uint16_t getDisplayWidth() const { return DISPLAY_WIDTH; }
  uint16_t getDisplayHeight() const { return DISPLAY_HEIGHT; }
  uint16_t getDisplayWidthBytes() const { return DISPLAY_WIDTH_BYTES; }
  uint32_t getBufferSize() const { return BUFFER_SIZE; }
#endif
  void clearScreen(uint8_t value) { pixels.fill(value); }
  uint8_t* lendFrameBufferStorage(uint32_t* size) {
    *size = BUFFER_SIZE;
    return pixels.data();
  }
  void returnFrameBufferStorage() {}
  bool inverted = false;
  bool isInverted() const { return inverted; }
  bool supportsAsyncRefresh() const { return false; }
  GrayscaleCapabilities grayscaleCapabilities(GrayscaleMode) const { return {}; }
#ifdef DRAW_PANEL_TRACE
  bool trace = false;
  void displayBuffer(RefreshMode mode, bool = false) {
    if (trace) std::printf("display %d\n", mode);
#else
  void displayBuffer(RefreshMode, bool = false) {
#endif
    if (expectedAtRefresh && std::memcmp(expectedAtRefresh, pixels.data(), pixels.size())) {
      std::fputs("owner differential failed: displayed frame bytes\n", stderr);
      std::exit(1);
    }
#ifdef TEST_THEME_PROFILES
    if (capturedAtRefresh) std::memcpy(capturedAtRefresh, pixels.data(), getBufferSize());
#endif
    ++refreshes;
#ifdef TEST_DISPLAY_CALLBACK
    testDisplayCallback();
#endif
  }
#ifdef DRAW_PANEL_TRACE
  void displayWindow(uint16_t x, uint16_t y, uint16_t w, uint16_t h, bool) {
    if (trace) std::printf("window-at %u %u %u %u\n", x, y, w, h);
  }
  void displayBufferAsync(RefreshMode mode) {
    if (trace) std::printf("async %d\n", mode);
  }
  void waitRefreshComplete() {
    if (trace) std::puts("wait");
  }
#else
  void displayWindow(uint16_t, uint16_t, uint16_t, uint16_t, bool) {}
  void displayBufferAsync(RefreshMode) {}
  void waitRefreshComplete() {}
#endif
  void drawImage(const uint8_t* bitmap, uint16_t x, uint16_t y, uint16_t width, uint16_t height) {
    for (int row = 0; row < height && y + row < DISPLAY_HEIGHT; ++row) {
      for (int col = 0; col < width && x + col < DISPLAY_WIDTH; ++col) {
        const bool white = bitmap[row * ((width + 7) / 8) + col / 8] & (0x80 >> (col % 8));
        const int bit = (y + row) * DISPLAY_WIDTH + x + col;
        auto& value = pixels[bit / 8];
        const uint8_t mask = 0x80 >> (bit % 8);
        value = white ? value | mask : value & ~mask;
      }
    }
  }
  void displayGrayscaleBase(RefreshMode, bool) {}
  bool displayGrayscaleBase(GrayscaleMode mode, RefreshMode, bool) { return mode == GrayscaleMode::Absolute; }
  bool displayRetainedGrayscaleOverlay(int, int, int, int, bool) { return false; }
  void preconditionGrayscale() {}
  void preconditionGrayscale(uint16_t, uint16_t, uint16_t, uint16_t) {}
  void copyGrayscaleLsbBuffers(const uint8_t*) {}
  void copyGrayscaleMsbBuffers(const uint8_t*) {}
  void cleanupGrayscaleBuffers(const uint8_t*) {}
  void displayGrayBuffer(bool) {}
  void writeGrayscalePlaneStrip(bool, const uint8_t*, uint16_t, uint16_t) {}
};
