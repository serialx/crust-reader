#pragma once

#include <xp_network_owner.h>

#include "SleepListSource.h"

struct WifiPresentation {
  ListBandPresentation::Receipt receipt;
  XpWifiPresentedText text;
};

bool deliverWifi(void* slot, const XpUiScene& scene, PresentationSource::Use visit, void* context, DetachedRows* out,
                 bool repeat);
