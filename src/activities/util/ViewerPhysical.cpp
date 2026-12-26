#include <Bitmap.h>
#include <GfxRenderer.h>
#include <HalStorage.h>
#include <xp_viewer_physical.h>

#include "MappedInputManager.h"

extern GfxRenderer renderer;
extern MappedInputManager mappedInputManager;

const XpViewerPhysical XP_VIEWER_PHYSICAL{[] {
                                            int x, y;
                                            return mappedInputManager.wasScreenLongPress(x, y);
                                          },
                                          [] { return display.getController() == HalDisplay::Controller::SSD1677; },
#if FREEINK_BAND_ONLY
                                          nullptr
#else
                                          [](HalFile* file, XpBitmap* reader, const XpViewerSize* s) {
                                            Bitmap bitmap(*file, *reader);
                                            return renderer.drawBitmap(bitmap, s->x, s->y, renderer.getScreenWidth(),
                                                                       renderer.getScreenHeight(), 0, 0);
                                          }
#endif
};
