#pragma once
#include <PresentationSource.h>

inline bool bands;
struct GfxRenderer {
  enum Orientation { Portrait, LandscapeClockwise, PortraitInverted, LandscapeCounterClockwise };
  Orientation orientation;
  PresentationSource source;
  std::vector<uint8_t> stored;
  const PresentationSource* displayedSource() const { return fault == Fault::Missing ? nullptr : &source; }
  uint8_t* getFrameBuffer() {
    assert(!bands);
    return fault == Fault::Missing ? nullptr : plane.data();
  }
  int getDisplayWidth() const { return residentpanel::width(); }
  int getDisplayHeight() const { return residentpanel::height(); }
  int getScreenWidth() const { return orientation % 2 ? getDisplayWidth() : getDisplayHeight(); }
  int getScreenHeight() const { return orientation % 2 ? getDisplayHeight() : getDisplayWidth(); }
  Orientation getOrientation() const { return orientation; }
  void getOrientedViewableTRBL(int* t, int* r, int* b, int* l) const {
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
  void drawRect(int x, int y, int w, int h, int thickness, bool black) {
    assert(!openFile && !bands && x == 6 && y == 3 && w == getScreenWidth() - 11 && h == getScreenHeight() - 9 &&
           thickness == 2 && black);
    events.emplace_back("border");
    plane[0] ^= 1;
  }
};
