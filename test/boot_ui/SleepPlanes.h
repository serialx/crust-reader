#pragma once

#include <string>

#define LOG_INF(...) (void)0
#define LOG_DBG(...) (void)0

struct HalDisplay {
  enum class GrayscaleMode { Absolute, Direct };
  enum Refresh { HALF_REFRESH };
  bool inverted = false;
  bool isInverted() const { return inverted; }
} display;
struct BoardConfig {
  static inline bool ssd, ultra;
  static bool usesSsd1677BandPath() { return ssd; }
  static bool usesUltraChipX4BandPath() { return ultra; }
};
struct Panel {
  bool supported, failBase;
  struct Caps {
    bool ok;
    bool supported() const { return ok; }
  };
  Caps grayscaleCapabilities(HalDisplay::GrayscaleMode) const { return {supported}; }
  void displayBuffer(HalDisplay::Refresh) { std::cout << "half "; }
  void displayGrayscaleBase(HalDisplay::Refresh) { std::cout << "base "; }
  bool displayGrayscaleBase(HalDisplay::GrayscaleMode mode) {
    std::cout << (mode == HalDisplay::GrayscaleMode::Absolute ? "absolute " : "direct ");
    return !failBase;
  }
  void copyGrayscaleLsbBuffers() { std::cout << "lsb "; }
  void copyGrayscaleMsbBuffers() { std::cout << "msb "; }
  void displayGrayBuffer() { std::cout << "gray "; }
};
struct ResidentImageFrame {
  static inline bool fail;
  bool installed = false;
  ResidentImageFrame(Panel&, int, void*) {}
  ~ResidentImageFrame() {
    if (installed) std::cout << "drop ";
  }
  void setPass(int pass) { std::cout << "pass" << pass << " "; }
  bool install() {
    std::cout << "install ";
    return installed = !fail;
  }
};
struct ViewerImagePresentation {
  Panel renderer;
  bool gray, absolute, complete = true, invertPixels = false;
  int paint = 0;
  bool showSleep(bool);
};
struct SleepOverlayPixels {
  Panel renderer;
  struct Background {
    bool fail;
    explicit operator bool() const { return true; }
    bool prepare() {
      std::cout << "prepare ";
      return !fail;
    }
    void reset() { std::cout << "reset "; }
  } background;
  int paint = 0;
  bool relative = false, ready = true;
  bool show(bool);
};
#include "planes.inc"

void planes() {
  for (const bool overlay : {false, true})
    for (const bool gray : {false, true})
      for (int board = 0; board < 3; ++board)
        for (const bool supported : {false, true})
          for (const bool inverted : {false, true})
            for (int failure = 0; failure < 4; ++failure) {
              BoardConfig::ssd = board == 0;
              BoardConfig::ultra = board == 2;
              display.inverted = inverted;
              ResidentImageFrame::fail = failure == 2;
              const Panel panel{supported, failure == 3};
              ViewerImagePresentation cover{panel, gray, gray && supported && BoardConfig::ssd};
              SleepOverlayPixels art{panel, {failure == 1}};
              bool ok = overlay ? art.show(gray) : cover.showSleep(false);
              std::cout << (ok ? "ok" : "err") << "\n";
            }
}
