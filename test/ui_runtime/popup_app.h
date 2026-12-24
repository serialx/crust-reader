#pragma once
#include <xp_app.h>

#include <cstdlib>

#include "../reader_lifecycle/physical_defaults.h"
#include "app_leaves.h"

// Install an app whose only live resource is the popup.
inline void installPopupApp(XpUiRect (*draw)(XpAppText)) {
  static const auto legacy = appTestLegacy();
  static auto resources = appTestResources();
  static const auto runtime = appTestRuntime();
  static const auto epub = unexpectedEpubLeaves();
  static XpAppCompatibility compatibility{};
  resources.popup_draw = draw;
  const XpAppPlatform platform{&legacy, &resources, &runtime, &epub};
  if (xp_app_init(&platform, &compatibility) != XP_APP_OK) std::abort();
}
