#pragma once

#include "ListBandPresentation.h"

#if FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3
#include <xp_simple_screen.h>

bool prepareReaderList(ListBandPresentation&, const XpUiScene&, const XpUiPaint&, const XpReaderListResources&);
bool deliverReaderList(const XpUiScene&, const XpUiPaint&, const XpReaderListResources&);
void* replayReaderList(const XpUiScene&, void*);
#endif
