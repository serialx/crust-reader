#pragma once
#include <BoardConfig.h>
#include <FreeInkUIGfxRenderer.h>
#include <xp_network_owner.h>
#include <xp_ui_network.h>

class MappedInputManager;
class GfxRenderer;

enum class NetworkMode { JOIN_NETWORK, CONNECT_CALIBRE, CREATE_HOTSPOT, USB_DRIVE, OPDS_BROWSER };
class NetworkModeSelectionActivity final {
 public:
  explicit NetworkModeSelectionActivity(GfxRenderer&, MappedInputManager&);
#if FREEINK_CAP_USB_MSC
  static constexpr int MAX_ITEM_COUNT = 5;
#else
  static constexpr int MAX_ITEM_COUNT = 4;
#endif
  void physicalLayout(XpUiSettingsLayout&);
  XpNetworkModeRows visibleRows() const;

 private:
  uint8_t rows[MAX_ITEM_COUNT]{};
  uint8_t rowCount = 0;
  MappedInputManager& mappedInput;
  GfxRenderer& renderer;
};
