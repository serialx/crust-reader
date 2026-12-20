#include <Logging.h>
#include <xp_dialog.h>

#include "activities/ActivityResult.h"
#include "activities/reader/RustReaderDrawing.h"

extern GfxRenderer renderer;
extern MappedInputManager mappedInputManager;

void xp_dialog_footer(XpUiRect clip, const XpAppText* labels) {
  drawReaderUtilityFooter(renderer, mappedInputManager, clip, labels);
}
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
void xp_dialog_deliver(const XpAppLegacy* legacy, void* parent, uint8_t kind, uint32_t value) {
  ActivityResult result;
  enum class Kind : uint8_t { Cancelled, Confirmed, Interval, MessageDismissed };
  switch (static_cast<Kind>(kind)) {
    case Kind::Cancelled:
      result.isCancelled = true;
      break;
    case Kind::Interval:
      result.data = IntervalResult{value};
      break;
    case Kind::Confirmed:
    case Kind::MessageDismissed:
      break;
  }
  legacy->deliver_result(parent, &result);
}
