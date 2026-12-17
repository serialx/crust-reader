#include "ConfirmationActivity.h"
ConfirmationActivity::ConfirmationActivity(GfxRenderer& renderer, MappedInputManager& input, const std::string& heading,
                                           const std::string& body, const std::string& cancelLabel,
                                           const std::string& confirmLabel)
    : DialogActivity("Confirmation", renderer, input),
      heading(heading),
      body(body),
      cancelLabel(cancelLabel),
      confirmLabel(confirmLabel) {}
XpDialogLaunch ConfirmationActivity::launch() const {
  const auto text = [](const std::string& s) {
    return XpAppText{reinterpret_cast<const uint8_t*>(s.data()), s.size()};
  };
  XpDialogLaunch out{};
  out.kind = XP_DIALOG_CONFIRMATION;
  out.heading = text(heading);
  out.body = text(body);
  out.cancel = text(cancelLabel);
  out.confirm = text(confirmLabel);
  return out;
}
void ConfirmationActivity::releaseLaunch() {
  std::string().swap(heading);
  std::string().swap(body);
  std::string().swap(cancelLabel);
  std::string().swap(confirmLabel);
}

#if FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3
#include "activities/reader/RustReaderDrawing.h"
#include "components/ListBandPresentation.h"
#include "components/UiAppHelpers.h"

std::unique_ptr<ListBandPresentation> prepareConfirmationFrame(GfxRenderer& renderer, const MappedInputManager& input,
                                                               const XpUiMetrics& metrics, const char* heading,
                                                               const char* body, uint8_t selection) {
  struct Contents {
    GfxRenderer& renderer;
    const MappedInputManager& input;
    const char* labels[4];
    const char* text(uint32_t handle) const { return handle >= 1 && handle <= 4 ? labels[handle - 1] : nullptr; }
  } displayed{renderer, input, {heading, body, tr(STR_CANCEL), tr(STR_CONFIRM)}};
  struct Arena {
    XpUiCommand commands[10];
    XpUiInteraction hits[3];
  };
  auto arena = makeUniqueNoThrow<Arena>();
  if (!arena) return {};
  XpUiUtilityState selected{};
  selected.kind = XP_UI_UTILITY_CONFIRMATION;
  selected.selected = selection;
  XpUiUtilityFacts facts{};
  sampleUtilityFacts(renderer, input, facts);
  const XpUiUtilityTexts labels{
      &displayed, [](void* p, uint32_t h) { return static_cast<Contents*>(p)->text(h); },
      [](void* p, uint32_t h, int32_t font, int16_t width, uint8_t style, uint8_t lines) -> int16_t {
        auto& self = *static_cast<Contents*>(p);
        const char* label = self.text(h);
        if (!label) return -1;
        freeink::ui::GfxRendererTarget target(self.renderer);
        target.setFont(0, font);
        freeink::ui::TextStyle format;
        format.bold = style;
        format.maxLines = lines;
        return freeink::ui::measureWrappedText(target, label, format, width).height;
      }};
  const XpUiBuffer buffer{arena->commands, arena->hits, 10, 3};
  XpUiUtilityFeedback feedback{};
  XpUiScene scene{};
  if (!xp_ui_utility_view(&selected, &facts, &metrics, &labels, &buffer, &feedback, &scene)) return {};
  auto frame = makeUniqueNoThrow<ListBandPresentation>(renderer, scene);
  XpUiPaint bindings{};
  bindings.context = &displayed;
  bindings.resource_valid = [](void* p, uint32_t h, uint32_t g) -> uint8_t {
    return g == 1 && (h == 1001 || static_cast<Contents*>(p)->text(h));
  };
  auto freeze = [](void* p, ListBandPresentation& frame, const XpUiCommand& c, XpUiRect clip) {
    auto& self = *static_cast<Contents*>(p);
    if (c.resource != 1001) return frame.text(c, clip, self.text(c.resource));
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
  if (!frame || !frame->prepare(bindings, freeze, true)) return {};
  return frame;
}
#endif
