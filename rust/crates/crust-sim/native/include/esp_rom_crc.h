#pragma once
#include <cstdint>
// Font installation is outside the firmware picker.
uint32_t esp_rom_crc32_le(uint32_t, const uint8_t*, uint32_t);
