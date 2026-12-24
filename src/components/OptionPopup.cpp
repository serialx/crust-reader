#include "OptionPopup.h"

#if FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3
#include "fontIds.h"

extern MappedInputManager mappedInputManager;

void OptionPopup::paintFrozen(GfxRenderer& renderer, int selection) const {
  const auto labels = mappedInputManager.mapLabels(tr(STR_BACK), tr(STR_SELECT), tr(STR_DIR_UP), tr(STR_DIR_DOWN));
  GUI.drawButtonHints(renderer, labels.btn1, labels.btn2, labels.btn3, labels.btn4);
  paintDialog<true>(renderer, selection);
}
#endif
