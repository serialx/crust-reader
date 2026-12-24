#pragma once

#include "ListBandPresentation.h"

#if FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3
#include "OptionPopup.h"

// Across an activity replacement, keep only the navigation inputs and the last sampled header.
class NavigationList : public OwnedPresentation {
 protected:
  GfxRenderer& renderer;
  ListBandPresentation::Receipt receipt;
  struct Kind : Operations {
    bool (*rebuild)(NavigationList&, DetachedRows&);
  };
  template <class Origin>
  static constexpr Kind kindOf(bool (*rebuild)(NavigationList&, DetachedRows&)) {
    return {{rows, destroy<Origin>}, rebuild};
  }
  NavigationList(const Kind& kind, GfxRenderer& renderer, const ListBandPresentation::Receipt& receipt);
  bool freeze(const XpUiScene&, const XpUiPaint&, ListBandPresentation::Freeze, DetachedRows&);

 public:
  static void handoff(GfxRenderer&, NavigationList*);

 private:
  const GfxRenderer::Orientation orientation;
  std::unique_ptr<SavedOptionDialog> options[2];
  bool ownOptions();
  static bool rows(OwnedPresentation*, Use, void*, DetachedRows*, bool);
};
#endif
