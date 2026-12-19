#include "DialogActivity.h"

#include "activities/OwnedLegacyActivity.h"
#include "activities/reader/RustReaderDrawing.h"

void DialogActivity::footer(XpUiRect clip, const XpAppText* labels) const {
  drawReaderUtilityFooter(renderer, mappedInput, clip, labels);
}
void xp_dialog_log(void* object, uint8_t code, uint32_t bytes) {
  using Log = DialogActivity::Log;
  const auto event = static_cast<Log>(code);
  const char* name = object ? nativeActivity(object)->dialog()->activityName() : "FullScreenMessage";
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
namespace {
// cppcheck-suppress constParameterPointer // Const here propagates to the Rust dialog entry points' mutable handle.
DialogActivity& dialog(void* object) { return *nativeActivity(object)->dialog(); }
}  // namespace
void xp_dialog_launch(void* object, XpDialogLaunch* out) { *out = dialog(object).launch(); }
void xp_dialog_release_launch(void* object) { dialog(object).releaseLaunch(); }
void xp_dialog_footer(void* object, XpUiRect clip, const XpAppText* labels) { dialog(object).footer(clip, labels); }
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
