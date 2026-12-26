#include <GfxRenderer.h>
#include <xp_ui.h>

#include "components/UITheme.h"

extern GfxRenderer renderer;

// Safe area for selection, sync and XTC. Only sync requests a header.
extern "C" XpUiRect xp_reader_rect(bool header) {
  const auto rect = header ? UITheme::getInstance().getHeaderRect(renderer, true, false)
                           : UITheme::getInstance().getScreenSafeArea(renderer, true, false);
  return {int16_t(rect.x), int16_t(rect.y), int16_t(rect.width), int16_t(rect.height)};
}
