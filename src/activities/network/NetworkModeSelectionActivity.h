#pragma once
#include <BoardConfig.h>
#include <FreeInkUIGfxRenderer.h>
#include <xp_network_owner.h>
#include <xp_ui_network.h>

#include "activities/Activity.h"

struct SleepListLeaf;
enum class NetworkMode { JOIN_NETWORK, CONNECT_CALIBRE, CREATE_HOTSPOT, USB_DRIVE, OPDS_BROWSER };
class NetworkModeSelectionActivity final : public Activity {
 public:
  explicit NetworkModeSelectionActivity(GfxRenderer&, MappedInputManager&);
#if FREEINK_CAP_USB_MSC
  static constexpr int MAX_ITEM_COUNT = 5;
#else
  static constexpr int MAX_ITEM_COUNT = 4;
#endif
  void physicalLayout(XpUiSettingsLayout&);
  XpNetworkModeRows visibleRows() const;
#if FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3
  bool describeSleepRow(const XpUiCommand&, SleepListLeaf&) const;
#endif
  void prepareResult(bool cancelled, uint8_t mode);

 private:
  uint8_t rows[MAX_ITEM_COUNT]{};
  uint8_t rowCount = 0;
  freeink::ui::GfxRendererTarget textTarget;
#if FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3
  const char* text(uint32_t) const;
#endif
};
