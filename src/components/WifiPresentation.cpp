#include <GfxRenderer.h>

#if FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3
#include <Memory.h>
#include <xp_network_owner.h>

#include "NavigationList.h"
#include "UITheme.h"
#include "WifiPresentation.h"
#include "activities/OwnedLegacyActivity.h"
#include "activities/network/WifiSelectionActivity.h"

extern GfxRenderer renderer;
extern MappedInputManager mappedInputManager;

namespace {
static_assert(sizeof(WifiPresentation) <= 108);  // Rust's retired wifi_view::Hits.
static_assert(alignof(WifiPresentation) <= 4);

struct Labels {
  void* owner;
  const XpWifiPresentedText& text;
};
bool stampWifi(GfxRenderer& renderer, ListBandPresentation& frame, const XpUiCommand& c, XpUiRect clip,
               const SleepListLeaf& leaf) {
  struct Widget {
    GfxRenderer& renderer;
    XpWifiPaintData data;
  } widget{renderer, {{leaf.labels[0], leaf.labels[1]}, static_cast<uint8_t>(leaf.iconId)}};
  char lines[2][64];
  if (widget.data.kind == XP_WIFI_DRAW_FLOW_TEXT) {
    widget.data.labels[1] = lines[0];
    widget.data.labels[2] = lines[1];
  }
  return frame.stamp(
      [](void* p, const XpGlyphTarget*, const XpUiCommand* c, XpUiRect clip) {
        auto& w = *static_cast<Widget*>(p);
        const auto& r = c->rect;
        if (w.data.kind == XP_WIFI_DRAW_SUBHEADER)
          GUI.drawSubHeader(w.renderer, Rect{r.x, r.y, r.w, r.h}, w.data.labels[0], w.data.labels[1]);
        else if (w.data.kind == XP_WIFI_DRAW_HELP)
          GUI.drawHelpText(w.renderer, Rect{r.x, r.y, r.w, r.h}, w.data.labels[0]);
        else
          xp_wifi_replay_text(c, clip, &w.data);
      },
      &widget, c, clip);
}
bool describe(void* raw, const XpUiCommand& c, SleepListLeaf& leaf) {
  auto& labels = *static_cast<Labels*>(raw);
  XpWifiPaintData data{};
  if (!xp_wifi_presented_labels(labels.owner, &c, &labels.text, &data)) return false;
  leaf.labels[0] = data.labels[0];
  switch (data.kind) {
    case XP_WIFI_DRAW_HEADER:
      leaf.kind = SleepListLeaf::Kind::Header;
      leaf.labels[1] = data.labels[1];
      leaf.back = true;
      break;
    case XP_WIFI_DRAW_FOOTER: {
      leaf.kind = SleepListLeaf::Kind::Footer;
      const auto mapped = mappedInputManager.mapLabels(data.labels[0], data.labels[1], data.labels[2], data.labels[3]);
      leaf.labels[0] = mapped.btn1;
      leaf.labels[1] = mapped.btn2;
      leaf.labels[2] = mapped.btn3;
      leaf.labels[3] = mapped.btn4;
      break;
    }
    default:
      leaf.kind = SleepListLeaf::Kind::Custom;
      leaf.iconId = data.kind;
      leaf.custom = stampWifi;
      if (data.kind == XP_WIFI_DRAW_SUBHEADER) leaf.labels[1] = data.labels[1];
      break;
  }
  return true;
}
bool freezeWifi(void* p, ListBandPresentation& frame, const XpUiCommand& c, XpUiRect clip) {
  SleepListLeaf leaf;
  return describe(p, c, leaf) && freezeListLeaf(renderer, frame, c, clip, leaf);
}

extern "C" void* xp_wifi_take_origin(void*, uint16_t);
extern "C" void xp_wifi_release_origin(void*);
extern "C" void* xp_wifi_rebuild_origin(void*, const XpWifiPresentedText*, void*, XpUiCommand*, uint16_t*);
extern "C" void xp_wifi_release_restored(void*);

class WifiOrigin final : public NavigationList {
  void* view;
  const XpWifiPresentedText text;

 public:
  WifiOrigin(const WifiPresentation& shown, void* view)
      : NavigationList(::renderer, shown.receipt), view(view), text(shown.text) {}
  ~WifiOrigin() override { xp_wifi_release_origin(view); }

 private:
  bool rebuild(DetachedRows& rows) override {
    OwnedLegacyActivity activity(makeUniqueNoThrow<WifiSelectionActivity>(renderer, mappedInputManager, false));
    auto commands = makeUniqueNoThrow<XpUiCommand[]>(receipt.commands);
    if (!activity.activity || !commands) return false;
    uint16_t used = receipt.commands;
    void* viewOwner = xp_wifi_rebuild_origin(view, &text, &activity, commands.get(), &used);
    if (!viewOwner) return false;
    Labels labels{viewOwner, text};
    const XpUiPaint bindings{&labels, nullptr, nullptr,
                             [](void*, uint32_t, uint32_t gen) -> uint8_t { return gen == 1; }, nullptr};
    const XpUiScene scene{commands.get(), nullptr, nullptr, 1, used, 0, 0, XP_UI_NONE, 0};
    const bool rebuilt = freeze(scene, bindings, freezeWifi, rows);
    xp_wifi_release_restored(viewOwner);
    return rebuilt;
  }
};
}  // namespace

extern "C" void xp_native_wifi_handoff(void* object, void* slot) {
  // A reader without a native activity requests handoff only after connection.
  if (object && !static_cast<WifiSelectionActivity*>(nativeActivity(object))->needsPopupHandoff()) return;
  const auto* source = renderer.presentationSource();
  if (!source || source != slot || source->replay != WifiPresentation::replay) return;
  const auto& shown = *static_cast<const WifiPresentation*>(slot);
  if (void* view = xp_wifi_take_origin(source->owner, shown.receipt.commands)) {
    auto* origin = new (std::nothrow) WifiOrigin(shown, view);
    if (!origin) xp_wifi_release_origin(view);
    NavigationList::handoff(renderer, origin);
  }
}

extern "C" void xp_native_wifi_forget(const void* slot) {
  renderer.forgetPresentation(static_cast<const PresentationSource*>(slot));
}

bool WifiPresentation::replay(void* owner, PresentationSource::Use use, void* context, DetachedRows* rows,
                              bool repeat) {
  const auto* source = renderer.presentationSource();
  if (!source || source->owner != owner || source->replay != replay) return false;
  const auto& shown = *reinterpret_cast<const WifiPresentation*>(source);
  const XpUiScene scene{
      xp_wifi_presented_commands(owner), nullptr, nullptr, 1, shown.receipt.commands, 0, 0, XP_UI_NONE, 0};
  Labels labels{owner, shown.text};
  if (repeat && rows) return captureNetworkSleepList(renderer, scene, shown.receipt, &labels, describe, *rows);
  auto frame = makeUniqueNoThrow<ListBandPresentation>(renderer, scene);
  if (!frame) return false;
  frame->replay(shown.receipt);
  const XpUiPaint bindings{&labels, nullptr, nullptr, [](void*, uint32_t, uint32_t gen) -> uint8_t { return gen == 1; },
                           nullptr};
  if (!frame->prepare(bindings, freezeWifi, true) || !frame->reproducesOriginal()) return false;
  return ListBandPresentation::deliver(std::move(frame), use, context, rows);
}
#endif
