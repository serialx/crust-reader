#pragma once
#include <GfxRenderer.h>
#include <xp_ffi.h>

struct ResidentImageFrame {
  using Paint = bool (*)(void*, const XpGlyphTarget&, uint8_t);
  Paint paint;
  void* context;
  ResidentImageFrame(GfxRenderer&, Paint p, void* c) : paint(p), context(c) {}
  ~ResidentImageFrame() { events.emplace_back("drop"); }
  bool prepare(bool) {
    assert(!openFile);
    events.emplace_back("prepare");
    uint8_t scratch[99]{};
    return fault != Fault::Prepare && paint(context, {.buffer = scratch, .rows = 1}, 0);
  }
  bool installPrepared(bool replace) {
    assert(replace);
    events.emplace_back("install");
    return fault != Fault::Install;
  }
  void repaintFirstBand() { events.emplace_back("repaint"); }
};
