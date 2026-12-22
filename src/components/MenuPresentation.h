#pragma once

#include "ListBandPresentation.h"

#if FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3
void* recordMenu(ListBandPresentation&, const XpUiScene&, void* slot, PresentationSource::Replay);
bool freezeNetworkModeRow(void*, ListBandPresentation&, const XpUiCommand&, XpUiRect);
bool deliverMenu(void* slot, const XpUiScene&, void* rows, PresentationSource::Use, void* context, DetachedRows*,
                 bool repeat);
#endif
