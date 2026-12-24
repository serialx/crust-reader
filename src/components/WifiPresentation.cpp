#include <GfxRenderer.h>

#if FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3
#include <Memory.h>
#include <xp_network_owner.h>

#include "MappedInputManager.h"
#include "NavigationList.h"
#include "UITheme.h"
#include "WifiPresentation.h"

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
bool describeWifi(void* raw, const XpUiCommand& c, SleepListLeaf& leaf) {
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
  return describeWifi(p, c, leaf) && freezeListLeaf(renderer, frame, c, clip, leaf);
}

extern "C" void* xp_wifi_take_origin(void*, uint16_t);
extern "C" void xp_wifi_release_origin(void*);
extern "C" void* xp_wifi_rebuild_origin(void*, const XpWifiPresentedText*, XpUiCommand*, uint16_t*);
extern "C" void xp_wifi_release_restored(void*);

class WifiOrigin final : public NavigationList {
  void* view;
  const XpWifiPresentedText text;

 public:
  WifiOrigin(const WifiPresentation& shown, void* view)
      : NavigationList(KIND, ::renderer, shown.receipt), view(view), text(shown.text) {}
  ~WifiOrigin() { xp_wifi_release_origin(view); }

 private:
  static bool rebuild(NavigationList& kept, DetachedRows& rows) {
    auto& self = static_cast<WifiOrigin&>(kept);
    auto commands = makeUniqueNoThrow<XpUiCommand[]>(self.receipt.commands);
    if (!commands) return false;
    uint16_t used = self.receipt.commands;
    void* viewOwner = xp_wifi_rebuild_origin(self.view, &self.text, commands.get(), &used);
    if (!viewOwner) return false;
    Labels labels{viewOwner, self.text};
    const XpUiPaint bindings{&labels, nullptr, nullptr,
                             [](void*, uint32_t, uint32_t gen) -> uint8_t { return gen == 1; }, nullptr};
    const XpUiScene scene{commands.get(), nullptr, nullptr, 1, used, 0, 0, XP_UI_NONE, 0};
    const bool rebuilt = self.freeze(scene, bindings, freezeWifi, rows);
    xp_wifi_release_restored(viewOwner);
    return rebuilt;
  }
  static constexpr Kind KIND = kindOf<WifiOrigin>(rebuild);
};
}  // namespace

extern "C" void xp_native_wifi_handoff(void* slot, PresentationSource::Replay expected) {
  const auto* source = renderer.presentationSource();
  if (!source || source != slot || source->replay != expected) return;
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

extern "C" uint16_t xp_native_wifi_loan(void* owner, PresentationSource::Replay expected, void** slot) {
  const auto* source = renderer.presentationSource();
  if (!source || source->owner != owner || source->replay != expected) return 0;
  const auto* shown = reinterpret_cast<const WifiPresentation*>(source);
  *slot = const_cast<WifiPresentation*>(shown);
  return shown->receipt.commands;
}

bool deliverWifi(void* slot, const XpUiScene& scene, PresentationSource::Use visit, void* context, DetachedRows* out,
                 bool repeat) {
  const auto& shown = *static_cast<const WifiPresentation*>(slot);
  if (shown.receipt.commands != scene.command_count) return false;
  Labels labels{shown.receipt.source.owner, shown.text};
  if (repeat) return captureNetworkSleepList(renderer, scene, shown.receipt, &labels, describeWifi, *out);
  auto frame = makeUniqueNoThrow<ListBandPresentation>(renderer, scene);
  if (!frame) return false;
  frame->replay(shown.receipt);
  const XpUiPaint bindings{&labels, nullptr, nullptr, [](void*, uint32_t, uint32_t gen) -> uint8_t { return gen == 1; },
                           nullptr};
  if (!frame->prepare(bindings, freezeWifi, true) || !frame->reproducesOriginal()) return false;
  return ListBandPresentation::deliver(std::move(frame), visit, context, out);
}
#endif
