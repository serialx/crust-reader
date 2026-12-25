#pragma once

#include <cstddef>
#include <cstdint>
#include <cstdio>
#include <cstring>

struct BmpHeader;

// How light the panel's four image gray levels look (black, dark, light, white;
// 0 = black, 255 = white), from the display driver. Panel-level dithering
// quantizes to these, splitting at the midpoints. Even spacing until set.
inline uint8_t g_panelGrayLevels[4] = {0, 85, 170, 255};
// "" for even spacing, else "_lv" + the four levels in hex: part of cached
// image names, so a panel with different levels converts its own copies.
inline char g_panelGrayLevelsTag[12] = "";
inline void setPanelGrayLevels(const uint8_t levels[4]) {
  memcpy(g_panelGrayLevels, levels, sizeof(g_panelGrayLevels));
  if (levels[0] == 0 && levels[1] == 85 && levels[2] == 170 && levels[3] == 255)
    g_panelGrayLevelsTag[0] = '\0';
  else
    snprintf(g_panelGrayLevelsTag, sizeof(g_panelGrayLevelsTag), "_lv%02x%02x%02x%02x", levels[0], levels[1], levels[2],
             levels[3]);
}
inline const char* panelGrayLevelsTag() { return g_panelGrayLevelsTag; }

struct GrayPlanePixel {
  bool write;
  bool black;
};

// level: 0=black, 1=dark, 2=light, 3=white. drawPixel(true) clears a bit.
constexpr GrayPlanePixel grayPlanePixel(uint8_t level, bool msb, bool absolute) {
  if (absolute) return {true, !(level == 3 || level == (msb ? 2 : 1))};
  return {msb ? (level == 1 || level == 2) : level == 1, false};
}

enum class BmpRowOrder { BottomUp, TopDown };

// Populates a 1-bit BMP header in the provided memory.
void createBmpHeader(BmpHeader* bmpHeader, int width, int height, BmpRowOrder rowOrder);

#include "Ditherers.h"
