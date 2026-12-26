#include <BoardConfig.h>
#include <Logging.h>

#include "components/icons/listIcons.h"

// Static Mask1 data in network_modes/rows.rs Mode order.
extern "C" const uint8_t* const XP_MODE_ICONS[] = {icon_wifi_32_bits, icon_library_32_bits, icon_radio_tower_32_bits,
#if FREEINK_CAP_USB_MSC
                                                   icon_usb_32_bits,
#else
                                                   nullptr,
#endif
                                                   icon_book_32_bits};

extern "C" void xp_mode_scroll(int32_t delta, uint16_t count) {
  LOG_DBG("LIST", "%s swipe delta=%d count=%d", "NetworkModeSelection", static_cast<int>(delta), count);
}

extern "C" void xp_mode_scene_error(bool invalid) {
  if (invalid)
    LOG_ERR("RUI", "Invalid scene in %s", "NetworkModeSelection");
  else
    LOG_ERR("RUI", "Cannot build scene in %s", "NetworkModeSelection");
}
