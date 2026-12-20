#include "NetworkUiBinding.h"

#include <GfxRenderer.h>

#include "MappedInputManager.h"
#include "components/UITheme.h"
#include "fontIds.h"

void networkui::progress(const GfxRenderer& renderer, XpUiRect rect, uint32_t received, uint32_t total) {
  const auto bar = xp_ui_network_calibre_progress(rect, received, total);
  if (!bar.label[0]) return;
  renderer.drawRect(bar.outline.x, bar.outline.y, bar.outline.w, bar.outline.h);
  if (bar.fill.w > 0) renderer.fillRect(bar.fill.x, bar.fill.y, bar.fill.w, bar.fill.h);
  renderer.drawCenteredText(UI_10_FONT_ID, bar.label_y, bar.label);
}

void networkui::paint(GfxRenderer& renderer, const MappedInputManager& input, const XpUiCommand& command, XpUiRect clip,
                      const Resource& resource) {
  const auto& r = command.rect;
  const Rect bounds{r.x, r.y, r.w, r.h};
  switch (resource.kind) {
    case Kind::Text:
      if (command.max_lines == 0 && command.align == 1)
        renderer.drawCenteredText(command.font, r.y, resource.labels[0], command.paint != 1,
                                  static_cast<EpdFontFamily::Style>(command.style));
      else
        renderer.drawUiText(command, clip, resource.labels[0]);
      break;
    case Kind::Header:
      GUI.drawHeader(renderer, bounds, resource.labels[0], resource.labels[1]);
      break;
    case Kind::Subheader:
      GUI.drawSubHeader(renderer, bounds, resource.labels[0], resource.labels[1]);
      break;
    case Kind::Footer: {
      const auto labels =
          input.mapLabels(resource.labels[0], resource.labels[1], resource.labels[2], resource.labels[3]);
      GUI.drawButtonHints(renderer, labels.btn1, labels.btn2, labels.btn3, labels.btn4);
      break;
    }
  }
}
