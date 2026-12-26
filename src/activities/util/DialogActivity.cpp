#include <Logging.h>
#include <xp_dialog.h>

#include "activities/reader/RustReaderDrawing.h"

extern GfxRenderer renderer;
extern MappedInputManager mappedInputManager;

#if !FREEINK_BAND_ONLY || XP_FBF_COMPARE || defined(XP_APP_TEST)
void xp_dialog_footer(XpUiRect clip, const XpAppText* labels) {
  drawReaderUtilityFooter(renderer, mappedInputManager, clip, labels);
}
#endif
void xp_dialog_log(const char* name, uint8_t code, uint32_t bytes) {
  enum class Log : uint8_t { Enter, Exit, Arena, Build, Paint, MessageBuild };
  const auto event = static_cast<Log>(code);
  switch (event) {
    case Log::Enter:
      LOG_DBG("ACT", "Entering activity: %s", name);
      break;
    case Log::Exit:
      LOG_DBG("ACT", "Exiting activity: %s", name);
      break;
    case Log::Arena:
      LOG_ERR("RUI", "Cannot allocate utility scene: %u bytes", static_cast<unsigned>(bytes));
      break;
    case Log::Build:
      LOG_ERR("RUI", "Cannot build scene in %s", name);
      break;
    case Log::Paint:
      LOG_ERR("RUI", "Invalid scene in %s", name);
      break;
    case Log::MessageBuild:
      LOG_ERR("RUI", "Cannot build full-screen message");
      break;
  }
}

extern "C" void xp_qr_bitmap_failure(size_t bytes) {
  LOG_ERR("QR", "Failed to allocate QR bitmap (%u bytes)", static_cast<unsigned>(bytes));
}
extern "C" void xp_qr_scratch_failure(size_t bytes) {
  LOG_ERR("QR", "Failed to allocate QR scratch (%u bytes)", static_cast<unsigned>(bytes));
}
