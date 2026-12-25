#pragma once
#include <stdint.h>
#include <xp_ffi.h>

namespace viewer {
// Hints in app/viewer/device/pages.rs. The Rust page is borrowed for this call.
struct HintPage {
  void* page;
  void (*image)(const void* page, const XpGlyphTarget&, uint8_t pass);
  // Eight bytes for each panel row of one pass, or null without memory.
  uint8_t* (*edge)(void* page, uint8_t pass);
  uint8_t flags;
  bool monoOnly, absolute;
};
bool captureHints(const HintPage&);
}  // namespace viewer
