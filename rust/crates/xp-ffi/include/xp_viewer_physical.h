#pragma once
#include <stddef.h>
#include <stdint.h>

#include "xp_ffi.h"

struct ViewerBitmap;
struct ViewerPage;
struct XpViewerSize {
  int32_t x, y, width, height;
  float cropX, cropY;
  bool gray, absolute;
};

// HAL ownership only. The caller holds the bitmap at a fixed address
// through close and owns each packed page until release or transfer.
struct XpViewerPhysical {
  bool (*overlay)();
  bool (*held)();
  void (*custom)();
  bool (*copy)(const char*, const char*, const char*, bool*);
  bool (*begin)();
  bool (*publish)(const XpViewerSize*, bool*, bool*);
  void (*cleanup)(bool);
  void (*fit)(XpViewerSize*, bool);
  uint8_t (*open)(ViewerBitmap*, const char*, XpViewerSize*, bool);
  void (*close)(ViewerBitmap*);
  bool (*rewind)(ViewerBitmap*);
  bool (*draw)(ViewerBitmap*, const XpViewerSize*);
  ViewerPage* (*pack)(ViewerBitmap*, const XpViewerSize*, bool, bool*);
  bool (*write)(void*, uint32_t, const uint8_t*, size_t);
  uint32_t (*generation)(const ViewerPage*);
  void (*release)(ViewerPage*);
  bool (*paint)(ViewerPage*, const XpGlyphTarget*, uint8_t pass);
};
extern "C" const XpViewerPhysical XP_VIEWER_PHYSICAL;
