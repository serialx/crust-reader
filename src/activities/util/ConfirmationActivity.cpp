#include "ConfirmationActivity.h"

#if FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3
#include <I18n.h>
#include <Memory.h>
#include <xp_dialog.h>

#include <cstring>

#include "activities/reader/RustReaderDrawing.h"
#include "components/ListBandPresentation.h"

extern GfxRenderer renderer;
extern MappedInputManager mappedInputManager;

std::unique_ptr<ListBandPresentation> prepareConfirmationFrame(GfxRenderer&, const MappedInputManager&,
                                                               const char* heading, const char* body,
                                                               uint8_t selection) {
  return std::unique_ptr<ListBandPresentation>(
      static_cast<ListBandPresentation*>(xp_app_confirmation_frame(heading, body, selection)));
}

extern "C" void* xp_confirmation_freeze(const XpUiScene* scene, const char* const labels[4]) {
  struct Contents {
    GfxRenderer& renderer;
    const MappedInputManager& input;
    const char* const* labels;
    const char* text(uint32_t handle) const { return handle >= 1 && handle <= 4 ? labels[handle - 1] : nullptr; }
  } displayed{renderer, mappedInputManager, labels};
  auto frame = makeUniqueNoThrow<ListBandPresentation>(renderer, *scene);
  XpUiPaint bindings{};
  bindings.context = &displayed;
  bindings.resource_valid = [](void* p, uint32_t h, uint32_t g) -> uint8_t {
    return g == 1 && (h == 1001 || static_cast<Contents*>(p)->text(h));
  };
  auto freeze = [](void* p, ListBandPresentation& frame, const XpUiCommand& c, XpUiRect clip) {
    if (c.resource != 1001) {
      const auto& self = *static_cast<Contents*>(p);
      return frame.text(c, clip, self.text(c.resource));
    }
    return frame.stamp(
        [](void* p, const XpGlyphTarget*, const XpUiCommand*, XpUiRect clip) {
          auto& self = *static_cast<Contents*>(p);
          const char* hints[] = {tr(STR_BACK), tr(STR_SELECT), tr(STR_DIR_UP), tr(STR_DIR_DOWN)};
          XpAppText labels[4]{};
          for (unsigned i = 0; i < 4; ++i) labels[i] = {reinterpret_cast<const uint8_t*>(hints[i]), strlen(hints[i])};
          drawReaderUtilityFooter(self.renderer, self.input, clip, labels);
        },
        p, c, clip);
  };
  if (!frame || !frame->prepare(bindings, freeze)) return {};
  return frame.release();
}
#endif
