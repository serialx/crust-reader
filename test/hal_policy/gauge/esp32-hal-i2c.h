#pragma once

#include <cstddef>
#include <cstdint>

constexpr int ESP_OK = 0;
int i2cWriteReadNonStop(uint8_t bus, uint16_t address, const uint8_t* command, size_t written, uint8_t* bytes,
                        size_t length, uint32_t timeout, size_t* received);
