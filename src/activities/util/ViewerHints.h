#pragma once
#include <stdint.h>
#include <xp_ffi.h>

namespace viewer {
// Hints in app/viewer/device/pages.rs. The Rust page is borrowed for this call.
struct HintPage {
  void* page;
  int32_t stride, height;
  uint8_t flags;
  bool monoOnly, absolute;
};
bool captureHints(const HintPage&);
}  // namespace viewer
// A zero row count starts a pass. A zero row count on return completes it.
// The renderer lends two 16-row scratch bands for the whole pass.
extern "C" bool xp_viewer_hint_next(void* page, XpGlyphTarget* band, uint8_t pass);
