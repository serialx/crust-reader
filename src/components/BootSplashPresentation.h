#pragma once

#include <GfxRenderer.h>
#include <xp_ui_boot.h>

// The entry call owns the command arena. Text and the logo are immutable flash resources.
class BootSplashPresentation {
  GfxRenderer& renderer;
  const char* const labels[3];
  static int32_t textWidth(void* context, uint32_t handle, int32_t font, uint8_t style);
  XpUiCommand commands[5]{};

 public:
  BootSplashPresentation(GfxRenderer& renderer, const char* version, const char* title, const char* subtitle)
      : renderer(renderer), labels{version, title, subtitle} {}

  bool prepare(XpUiScene& scene);
  XpUiPaint resources();
};
