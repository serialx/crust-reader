#include <GfxRenderer.h>
#include <xp_ui_network.h>

#include "UITheme.h"
#include "fontIds.h"

extern GfxRenderer renderer;

extern "C" uint8_t xp_transfer_layout(XpUiCalibreLayout* out) {
  const auto& m = UITheme::getInstance().getMetrics();
  *out = {{0, 0, static_cast<int16_t>(renderer.getScreenWidth()), static_cast<int16_t>(renderer.getScreenHeight())},
          UI_10_FONT_ID,
          UI_12_FONT_ID,
          SMALL_FONT_ID,
          static_cast<int16_t>(m.topPadding),
          static_cast<int16_t>(m.headerHeight),
          static_cast<int16_t>(m.tabBarHeight),
          static_cast<int16_t>(m.verticalSpacing),
          static_cast<int16_t>(m.contentSidePadding),
          static_cast<int16_t>(m.progressBarHeight),
          0,
          0,
          0,
          0};
  return GUI.homeThemeKind();
}

#if FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3
#include <Memory.h>

#include "MappedInputManager.h"
#include "SleepListSource.h"
#include "util/QrUtils.h"
extern MappedInputManager mappedInputManager;

namespace {
// All pointers in Labels refer to flash or to the published Rust frame.
// The receipt is unregistered before the renderer rewrites any labels.
struct Labels {
  const char *title, *exit, *ssid, *address;
  const char* text[12];
  XpUiCalibreProgress bar;
  bool calibre;
};
struct Capture {
  Labels labels;
  uint64_t* receipt;
};
struct Record {
  ListBandPresentation::Receipt receipt;
  Labels labels;
  const XpUiCommand* commands;
};
static_assert(sizeof(Record) <= 256 && alignof(Record) <= alignof(uint64_t));

struct Operands {
  const Labels& labels;
  std::unique_ptr<uint8_t[]>* modules = nullptr;
};
bool stamp(GfxRenderer& gfx, ListBandPresentation& frame, const XpUiCommand& c, XpUiRect clip,
           const SleepListLeaf& leaf) {
  struct Label {
    GfxRenderer& gfx;
    const SleepListLeaf& leaf;
  } label{gfx, leaf};
  return frame.stamp(
      [](void* p, const XpGlyphTarget*, const XpUiCommand* cmd, XpUiRect clip) {
        auto& [gfx, leaf] = *static_cast<Label*>(p);
        const auto& r = cmd->rect;
        const auto* text = leaf.labels[0];
        switch (cmd->resource) {
          case XP_UI_CALIBRE_SUBHEADER:
          case XP_UI_WEB_SUBHEADER:
            GUI.drawSubHeader(gfx, Rect{r.x, r.y, r.w, r.h}, text, leaf.labels[1]);
            break;
          case XP_UI_CALIBRE_PROGRESS:
            if (!text[0]) break;
            gfx.drawRect(r.x, r.y, r.w, r.h);
            if (leaf.transfer.fill > 0) gfx.fillRect(r.x + 2, r.y + 2, leaf.transfer.fill, r.h - 4);
            gfx.drawCenteredText(UI_10_FONT_ID, leaf.transfer.y, text);
            break;
          default:
            if (!cmd->max_lines && cmd->align == 1)
              gfx.drawCenteredText(cmd->font, r.y, text, cmd->paint != 1,
                                   static_cast<EpdFontFamily::Style>(cmd->style));
            else
              gfx.drawUiText(*cmd, clip, text);
        }
      },
      &label, c, clip);
}
bool qr(GfxRenderer& gfx, ListBandPresentation& frame, const XpUiCommand& c, XpUiRect clip, const SleepListLeaf& leaf) {
  return QrUtils::freeze(frame, gfx, leaf.labels[0], c, clip);
}
bool describe(void* raw, const XpUiCommand& c, SleepListLeaf& leaf) {
  const auto& ops = *static_cast<Operands*>(raw);
  const auto& l = ops.labels;
  switch (c.resource) {
    case XP_UI_NETWORK_HEADER:
      leaf.kind = SleepListLeaf::Kind::Header;
      leaf.labels[0] = l.title;
      leaf.back = true;
      return true;
    case XP_UI_NETWORK_FOOTER: {
      leaf.kind = SleepListLeaf::Kind::Footer;
      const auto hints = mappedInputManager.mapLabels(l.exit, "", "", "");
      leaf.labels[0] = hints.btn1;
      leaf.labels[1] = hints.btn2;
      leaf.labels[2] = hints.btn3;
      leaf.labels[3] = hints.btn4;
      return true;
    }
    case XP_UI_CALIBRE_SUBHEADER:
    case XP_UI_WEB_SUBHEADER:
      leaf.kind = SleepListLeaf::Kind::Custom;
      leaf.custom = stamp;
      leaf.labels[0] = l.ssid;
      leaf.labels[1] = l.address;
      return true;
    case XP_UI_CALIBRE_PROGRESS:
      leaf.kind = SleepListLeaf::Kind::Custom;
      leaf.custom = stamp;
      leaf.labels[0] = l.bar.label;
      leaf.transfer = {l.bar.fill.w, l.bar.label_y};
      return true;
    default:
      break;
  }
  const auto index = c.resource - (l.calibre ? uint32_t{XP_UI_CALIBRE_SUBHEADER} : uint32_t{XP_UI_WEB_SUBHEADER});
  if (index >= std::size(l.text) || !l.text[index]) return false;
  leaf.labels[0] = l.text[index];
  if (l.calibre) return true;
  leaf.kind = SleepListLeaf::Kind::Custom;
  leaf.custom = stamp;
  if (c.resource == XP_UI_WEB_WIFI_QR || c.resource == XP_UI_WEB_URL_QR) {
    leaf.custom = qr;
    if (ops.modules) {
      const auto* text = leaf.labels[0];
      leaf.kind = SleepListLeaf::Kind::Qr;
      leaf.qr = {};
      if (!QrUtils::makeModules(reinterpret_cast<const uint8_t*>(text), strlen(text), *ops.modules, leaf.qr.size,
                                leaf.qr.modules))
        return false;
      leaf.labels[0] = reinterpret_cast<const char*>(ops.modules->get());
    }
  }
  return true;
}
bool freeze(void* p, ListBandPresentation& frame, const XpUiCommand& c, XpUiRect clip) {
  SleepListLeaf leaf;
  return describe(p, c, leaf) && freezeListLeaf(renderer, frame, c, clip, leaf);
}
bool prepare(ListBandPresentation& frame, Operands& ops) {
  const XpUiPaint bindings{&ops, nullptr, nullptr,
                           [](void*, uint32_t handle, uint32_t generation) -> uint8_t {
                             return generation == 1 &&
                                    (handle == XP_UI_NETWORK_HEADER || handle == XP_UI_NETWORK_FOOTER ||
                                     (handle >= XP_UI_WEB_SUBHEADER && handle <= XP_UI_WEB_ALTERNATE_URL) ||
                                     (handle >= XP_UI_CALIBRE_SUBHEADER && handle <= XP_UI_CALIBRE_COMPLETED_TEXT));
                           },
                           nullptr};
  return frame.prepare(bindings, freeze, true);
}
bool replay(void* p, PresentationSource::Use use, void* context, DetachedRows* rows, bool repeat) {
  const auto& saved = *static_cast<Record*>(p);
  if (renderer.presentationSource() != &saved.receipt.source) return false;
  const XpUiScene scene{saved.commands, nullptr, nullptr, 1, saved.receipt.commands, 0, 0, XP_UI_NONE, 0};
  std::unique_ptr<uint8_t[]> modules;
  Operands ops{saved.labels, rows ? &modules : nullptr};
  if (rows && (repeat || rows->forSleep))
    return captureNetworkSleepList(renderer, scene, saved.receipt, &ops, describe, *rows);
  auto frame = makeUniqueNoThrow<ListBandPresentation>(renderer, scene);
  if (!frame) return false;
  frame->replay(saved.receipt);
  return prepare(*frame, ops) && frame->reproducesOriginal() &&
         ListBandPresentation::deliver(std::move(frame), use, context, rows);
}
}  // namespace

bool recordTransfer(ListBandPresentation& frame, const XpUiScene& scene, void* raw, const char*& name) {
  const auto& capture = *static_cast<Capture*>(raw);
  auto& saved = *new (capture.receipt) Record{};
  saved.labels = capture.labels;
  saved.commands = scene.commands;
  saved.receipt.source = {&saved, replay};
  saved.receipt.commands = scene.command_count;
  name = saved.labels.calibre ? "CalibreConnect" : "Web server";
  frame.record(saved.receipt);
  Operands ops{saved.labels};
  return prepare(frame, ops) && frame.install();
}
extern "C" void xp_transfer_forget(uint64_t* slot) {
  const auto* source = renderer.presentationSource();
  if (source && source->owner == slot) renderer.forgetPresentation(source);
}
#endif
