#pragma once

#include <PresentationSource.h>

#if FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3
bool restorePopupUnderlay(GfxRenderer&, const PresentationSource*);
#endif
