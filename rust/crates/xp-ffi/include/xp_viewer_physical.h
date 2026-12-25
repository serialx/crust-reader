#pragma once
#include <stddef.h>
#include <stdint.h>

#include "xp_ffi.h"

class HalFile;
struct XpBitmap;
struct XpViewerSize {
  int32_t x, y, width, height;
  float cropX, cropY;
  bool gray, absolute;
};

// HAL steps of the picture viewer. Rust owns the open BMP and the packed page.
struct XpViewerPhysical {
  bool (*overlay)();
  bool (*held)();
  void (*custom)();
  bool (*copy)(const char*, const char*, const char*, bool*);
  bool (*begin)();
  bool (*publish)(const XpViewerSize*, bool*, bool*);
  void (*cleanup)(bool);
  void (*fit)(XpViewerSize*, bool);
  // The panel has measured gray levels for absolute pictures.
  bool (*measured)();
  // Null on boards without a frame buffer. The file and its reader are borrowed for the call.
  bool (*draw)(HalFile*, XpBitmap*, const XpViewerSize*);
};
extern "C" const XpViewerPhysical XP_VIEWER_PHYSICAL;
