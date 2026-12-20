#pragma once
#include <PanelDrivers.h>
#include <sdkconfig.h>

#if FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3
#include <cstdint>
#include <memory>

class GfxRenderer;
class MappedInputManager;
class ListBandPresentation;
std::unique_ptr<ListBandPresentation> prepareConfirmationFrame(GfxRenderer&, const MappedInputManager&,
                                                               const char* heading, const char* body,
                                                               uint8_t selection);
#endif
