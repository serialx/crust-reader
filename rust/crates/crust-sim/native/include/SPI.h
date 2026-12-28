#pragma once
struct SPISettings {
  int _clock;
  SPISettings(int = 0, int = 0, int = 0) {}
};
constexpr int MSBFIRST = 1, SPI_MODE0 = 0;
