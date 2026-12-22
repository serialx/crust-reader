#include "ListBandPresentation.h"

#if FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3
#include <Memory.h>
#include <xp_app.h>

#include "CrossPointSettings.h"
#include "components/NavigationList.h"
#include "components/PopupPresentation.h"
#include "components/SleepListSource.h"
#include "components/UITheme.h"
extern GfxRenderer renderer;
extern MappedInputManager mappedInputManager;

bool ListBandPresentation::footer(const XpUiCommand& command, XpUiRect clip, MappedInputManager::Labels labels) {
  struct Footer {
    GfxRenderer& renderer;
    const BaseTheme& theme;
    MappedInputManager::Labels labels;
  };
  auto paint = [](void* p, const XpGlyphTarget*, const XpUiCommand*, XpUiRect) {
    auto& f = *static_cast<Footer*>(p);
    f.theme.drawButtonHints(f.renderer, f.labels.btn1, f.labels.btn2, f.labels.btn3, f.labels.btn4);
  };
  Footer footer{renderer, GUI, labels};
  return stamp(paint, &footer, command, clip);
}

extern "C" bool xp_app_home_record_art(void*, const XpHomeSleepArt*, const char*, XpUiRect, const XpUiCommand*,
                                       XpUiRect, XpUiPlan*, uint8_t);

namespace {
using Receipt = ListBandPresentation::Receipt;
static_assert(sizeof(Receipt) == 52 && alignof(Receipt) <= alignof(XpUiCommand));

bool recordHomeArt(void* ctx, GfxRenderer& gfx, XpUiPlan* plan, const XpHomeSleepArt& art, const char* path,
                   const XpUiCommand& command, XpUiRect clip) {
  const XpUiRect screen{0, 0, static_cast<int16_t>(gfx.getScreenWidth()), static_cast<int16_t>(gfx.getScreenHeight())};
  const auto previous = gfx.getClipRect();
  gfx.setClipRect(clip.x, clip.y, clip.w, clip.h);
  const bool ready =
      xp_app_home_record_art(ctx, &art, path, screen, &command, clip, plan, static_cast<uint8_t>(gfx.getOrientation()));
  gfx.setClipRect(previous[0], previous[1], previous[2], previous[3]);
  return ready;
}

bool freezeHome(void* ctx, ListBandPresentation& frame, const XpUiCommand& c, XpUiRect clip) {
  XpAppHomeBandLeaf leaf{};
  XpHomeSleepArt art{};
  const auto kind = xp_app_home_sleep_operand(ctx, &c, &leaf, &art);
  switch (kind) {
    case XP_APP_HOME_BAND_TEXT:
      return frame.text(c, clip, leaf.text);
    case XP_APP_HOME_BAND_HEADER:
      return frame.screenHeader(c, clip, leaf.text, nullptr, false);
    case XP_APP_HOME_BAND_RESIDENT:
      return recordHomeArt(ctx, renderer, frame.recordingList(), art, leaf.text, c, clip);
    case XP_APP_HOME_BAND_FOOTER:
      return frame.footer(c, clip,
                          mappedInputManager.mapLabels(leaf.labels[0], leaf.labels[1], leaf.labels[2], leaf.labels[3]));
    default:
      return false;
  }
}

bool freezeHomeArt(GfxRenderer& renderer, ListBandPresentation& frame, const XpUiCommand& cmd, XpUiRect clip,
                   const SleepListLeaf& leaf) {
  return recordHomeArt(nullptr, renderer, frame.recordingList(), leaf.home, leaf.labels[0], cmd, clip);
}

bool homeSleepLeaf(void* owner, const XpUiCommand& cmd, SleepListLeaf& leaf) {
  XpAppHomeBandLeaf value{};
  XpHomeSleepArt art{};
  switch (xp_app_home_sleep_operand(owner, &cmd, &value, &art)) {
    case XP_APP_HOME_BAND_TEXT:
      leaf.labels[0] = value.text;
      return true;
    case XP_APP_HOME_BAND_HEADER:
      leaf.kind = SleepListLeaf::Kind::Header;
      leaf.labels[0] = value.text;
      return true;
    case XP_APP_HOME_BAND_FOOTER: {
      leaf.kind = SleepListLeaf::Kind::Footer;
      const auto labels =
          mappedInputManager.mapLabels(value.labels[0], value.labels[1], value.labels[2], value.labels[3]);
      leaf.labels[0] = labels.btn1;
      leaf.labels[1] = labels.btn2;
      leaf.labels[2] = labels.btn3;
      leaf.labels[3] = labels.btn4;
      return true;
    }
    case XP_APP_HOME_BAND_RESIDENT:
      leaf.kind = SleepListLeaf::Kind::Custom;
      leaf.custom = freezeHomeArt;
      leaf.home = art;
      leaf.labels[0] = value.text;
      return true;
    default:
      return false;
  }
}
}  // namespace

extern "C" const void* xp_native_home_current(const void* owner, XpSplashReplay expected) {
  const auto* source = renderer.presentationSource();
  return source && source->owner == owner && source->replay == expected ? source : nullptr;
}

extern "C" bool xp_native_home_band_replay(const void* slot, uint32_t signature, const XpUiScene* scene,
                                           const XpUiPaint* resources, XpSplashUse use, void* context,
                                           DetachedRows* serial, bool repeat) {
  const auto& receipt = *static_cast<const Receipt*>(slot);
  if (repeat)
    return captureSleepList(renderer, scene->commands, scene->command_count, receipt, resources->context, homeSleepLeaf,
                            *serial);
  auto frame = makeUniqueNoThrow<ListBandPresentation>(renderer, *scene);
  if (!frame) return false;
  frame->replay(receipt);
  UiPlanMetrics metrics(renderer.getFontMap().raw());
  if (!frame->prepare(*resources, freezeHome, true)) return false;
  const bool samePlan = signature && signature == frame->homePlanSignature();
  if (!samePlan && !frame->reproducesOriginal()) return false;
  return ListBandPresentation::deliver(std::move(frame), use, context, serial);
}

namespace {
class HomeNavigation final : public NavigationList {
 public:
  HomeNavigation(const Receipt& home, const void* widths, uint32_t signature)
      : NavigationList(::renderer, home),
        navigation(xp_app_home_navigation_take(home.source.owner, widths)),
        signature(signature) {}
  ~HomeNavigation() override { xp_app_home_navigation_drop(navigation); }

 private:
  void* navigation;
  const uint32_t signature;
  bool rebuild(DetachedRows& rows) override {
    return navigation && xp_app_home_navigation_replay(navigation, &receipt, signature, &rows);
  }
};
}  // namespace

extern "C" void xp_native_home_band_handoff(const void* slot, const void* widths, uint32_t signature) {
  const auto& home = *static_cast<const Receipt*>(slot);
  NavigationList::handoff(renderer, new (std::nothrow) HomeNavigation(home, widths, signature));
}

extern "C" void xp_native_home_restore_cover_underlay(const void* slot) {
  const auto* source = renderer.presentationSource();
  if (!source || source != slot) return;
  const auto& receipt = *static_cast<const Receipt*>(slot);
  const auto first = receipt.popups[0];
  const auto second = receipt.popups[1];
  receipt.popups[0] = {};
  receipt.popups[1] = {};
  if (!restorePopupUnderlay(renderer, source)) {
    receipt.popups[0] = first;
    receipt.popups[1] = second;
  }
}

extern "C" void xp_native_home_band_forget(const void* owner) {
  auto* source = renderer.presentationSource();
  if (source && source->owner == owner) renderer.forgetPresentation(source);
}

extern "C" void xp_app_column_damage(void* history, uint8_t screen, const XpUiPlan* plan, uint32_t seed,
                                     XpDisplayHomeWindow* window);

uint32_t ListBandPresentation::homePlanSignature() const {
  if (!listPlan || (original && preview.capture) || !BoardConfig::usesUc8279dBandPath()) return 0;
  return xp_ui_plan_signature(listPlan.get(), 2166136261u ^ static_cast<uint32_t>(invert));
}

void ListBandPresentation::setWindow(WindowScreen screen, void* history, const XpUiPlan* plan, uint32_t underlay) {
  const uint32_t seed = 2166136261u ^ underlay ^ static_cast<uint32_t>(wireInverted != invert);
  homeSource.window = {};
  xp_app_column_damage(history, static_cast<uint8_t>(screen), plan, seed, &homeSource.window);
  if (homeSource.window.current) homeSource.source.struct_size = sizeof(homeSource);
}

bool ListBandPresentation::listWindow(WindowScreen screen, void* history, const XpUiPlan* toolbar) {
  if (target.orientation != GfxRenderer::Portrait ||
      (display.getController() != HalDisplay::Controller::UC8253 && !BoardConfig::usesUc8279dBandPath()))
    return true;
  if (BoardConfig::usesUc8279dBandPath() && !listPlan) return true;
  if (recording) recording->listWindows = true;
  if (screen == WindowScreen::PopupUnderlay) {
    setWindow(screen, nullptr, nullptr);
    return true;
  }
  if (toolbar) {
    // The direct toolbar plan includes the action labels and dialog.
    setWindow(screen, history, toolbar);
    return true;
  }
  if (popupCount > 1 || (popupCount && !popupPlans)) return true;

  uint32_t underlay = 0;
  if (raster) {
    // UC8279d records the toolbar and its dialog separately above the borrowed page.
    if (screen != WindowScreen::Toolbar || !listPlan) return true;
    if (hasActionUnderlay) {
      const auto& actions = *static_cast<const ListBandPresentation*>(rasterOwner);
      if (!actions.popupPlans) return true;
      for (unsigned i = 0; i < actions.popupCount; ++i)
        underlay = xp_ui_plan_signature(actions.popupPlans[i].get(), underlay);
    }
    if (popupCount) underlay = xp_ui_plan_signature(listPlan.get(), underlay);
  } else if (popupCount) {
    // Replay verified the list below the popup.
    if (!original || checkedPopups != 0) return true;
    underlay = original->pixelDigest;
  }
  setWindow(screen, history, popupCount ? popupPlans[0].get() : listPlan.get(), underlay);
  return true;
}

void ListBandPresentation::homeWindow(void* history) {
  if (listPlan && target.orientation == GfxRenderer::Portrait &&
      (display.getController() == HalDisplay::Controller::UC8253 || BoardConfig::usesUc8279dBandPath()))
    setWindow(WindowScreen::List, history, listPlan.get());
}

extern "C" void* xp_native_home_band_prepare(const XpUiScene* scene, const XpUiPaint* resources, void* owner,
                                             void* slot, void* history, XpUiCommand* cut, XpSplashReplay replay,
                                             uint32_t* signature) {
  auto frame = makeUniqueNoThrow<ListBandPresentation>(renderer, *scene);
  if (!frame) return nullptr;
  auto* receipt = ::new (slot) Receipt{{owner, replay}, {}, 0, scene->command_count};
  frame->record(*receipt);
  frame->homeTitle = cut;
  if (!frame->prepare(*resources, freezeHome, true) || !frame->install()) return nullptr;
  if (cut) cut->generation = fontTableGeneration.load(std::memory_order_acquire);
  frame->homeTitle = nullptr;
  *signature = frame->homePlanSignature();
  frame->homeWindow(history);
  return frame.release();
}

extern "C" void xp_native_home_band_release(void* ptr) {
  auto* frame = static_cast<ListBandPresentation*>(ptr);
  frame->publishRecord();
  LOG_INF("FBF", "Home bands=%u", frame->bands());
  delete frame;
}
#endif
