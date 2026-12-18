#pragma once
#include <PresentationSource.h>

inline bool bands;
struct GfxRenderer {
  enum Orientation { Portrait, LandscapeClockwise, PortraitInverted, LandscapeCounterClockwise };
  Orientation orientation;
  PresentationSource source;
  std::vector<uint8_t> stored;
  bool strip = false;
  const PresentationSource* displayedSource() { return fault == Fault::Missing ? nullptr : &source; }
  void publishPresentation(const PresentationSource* p) {
    assert(p == &source);
    events.emplace_back("publish");
  }
  uint8_t* getFrameBuffer() {
    assert(!bands);
    return fault == Fault::Missing ? nullptr : plane.data();
  }
  int getDisplayWidth() { return residentpanel::width(); }
  int getDisplayHeight() { return residentpanel::height(); }
  int getScreenWidth() { return orientation % 2 ? getDisplayWidth() : getDisplayHeight(); }
  int getScreenHeight() { return orientation % 2 ? getDisplayHeight() : getDisplayWidth(); }
  Orientation getOrientation() { return orientation; }
  void getOrientedViewableTRBL(int* t, int* r, int* b, int* l) {
    *t = 2;
    *r = 3;
    *b = 4;
    *l = 5;
  }
  bool storeBwBuffer() {
    assert(!openFile && !bands && stored.empty());
    events.emplace_back("store");
    if (fault == Fault::Store) return false;
    stored = plane;
    return true;
  }
  void restoreBwBuffer() {
    assert(!stored.empty() && plane != stored);
    events.emplace_back("restore");
    plane = stored;
    stored.clear();
  }
  void beginStripTarget(uint8_t*, int, int) { strip = true; }
  void endStripTarget() { strip = false; }
  void drawRect(int x, int y, int w, int h, int thickness, bool black) {
    assert(!openFile && strip == bands && x == 6 && y == 3 && w == getScreenWidth() - 11 &&
           h == getScreenHeight() - 9 && thickness == 2 && black);
    events.emplace_back("border");
    if (!bands) plane[0] ^= 1;
  }
};
struct FakeDisplay {
  bool isInverted() { return false; }
  void cleanupGrayscaleBuffers(const uint8_t* p) {
    assert(!p);
    events.emplace_back("cleanup");
  }
};
inline FakeDisplay display;
