#pragma once

namespace BoardConfig {
enum class DisplayController { UC8253, UC8279d, UC8279, UC8179 };
inline struct {
  int displayWidth = 792, displayHeight = 528;
  DisplayController displayController = DisplayController::UC8253;
} ACTIVE;
inline bool usesX4BandPath() { return ACTIVE.displayController == DisplayController::UC8279; }
inline bool usesUc8279dBandPath() { return ACTIVE.displayController == DisplayController::UC8279d; }
}  // namespace BoardConfig
