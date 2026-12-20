#pragma once

#include "ListBandPresentation.h"

#if FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3
#include <FreeInkUICore.h>
#include <xp_app.h>

// The activity resolves visible labels and flash icons while its model is still alive.
struct SleepListLeaf {
  enum class Kind { Text, Header, Footer, Icon, Bytes, Qr, Custom, Prepared, PreparedBytes, SceneClippedIcon };
  Kind kind = Kind::Text;
  const char* labels[4]{};
  union {
    freeink::ui::BitmapRef icon{};
    XpHomeSleepArt home;
    uint32_t iconId;
    struct {
      void* (*acquire)(GfxRenderer&, const XpUiCommand&, const SleepListLeaf&);
      void (*release)(void*);
      void* owner;
      size_t size;
      uint32_t visibleTextOffset;
    } prepared;
    struct {
      size_t size;
      uint32_t visibleTextOffset;
    } bytes;
    struct {
      size_t size;
      uint8_t modules;
    } qr;
    struct {
      uint32_t received, total;
    } progress;
    struct {
      int16_t fill, y;
    } transfer;
  };
  SleepListLeaf() {}
  bool needsPreparation() const { return kind == Kind::Prepared || kind == Kind::PreparedBytes; }
  bool back = false;
  using Freeze = bool (*)(GfxRenderer&, ListBandPresentation&, const XpUiCommand&, XpUiRect, const SleepListLeaf&);
  Freeze custom = nullptr;
};

bool freezeListLeaf(GfxRenderer&, ListBandPresentation&, const XpUiCommand&, XpUiRect, const SleepListLeaf&);
using DescribeSleepLeaf = bool (*)(void*, const XpUiCommand&, SleepListLeaf&);
// The dialog's parent stays on the navigation stack under the render lock.
bool captureSuspendedList(GfxRenderer&, const XpUiCommand*, const ListBandPresentation::Receipt&, DescribeSleepLeaf,
                          DetachedRows&);
bool captureNetworkSleepList(GfxRenderer&, const XpUiScene&, const ListBandPresentation::Receipt&, void*,
                             DescribeSleepLeaf, DetachedRows&);
bool captureSleepList(GfxRenderer&, const XpUiCommand*, unsigned capacity, const ListBandPresentation::Receipt&, void*,
                      DescribeSleepLeaf, DetachedRows&, DetachedRows* underlay = nullptr,
                      const OptionPopup* dialog = nullptr, int selection = 0);
#endif
