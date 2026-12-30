#include <gtest/gtest.h>

#include <cstdint>

#include "BitmapHelpers.h"
#include "Ditherers.h"

TEST(PanelGrayLevels, EvenLevelsKeepBalancedThresholds) {
  const uint8_t even[4] = {0, 85, 170, 255};
  setPanelGrayLevels(even);
  int value = -1;
  EXPECT_EQ(quantizePanelLevel(42, value), 0);
  EXPECT_EQ(quantizePanelLevel(43, value), 1);
  EXPECT_EQ(value, 85);
  EXPECT_EQ(quantizePanelLevel(127, value), 1);
  EXPECT_EQ(quantizePanelLevel(128, value), 2);
  EXPECT_EQ(quantizePanelLevel(212, value), 2);
  EXPECT_EQ(quantizePanelLevel(213, value), 3);
  EXPECT_STREQ(panelGrayLevelsTag(), "");  // cached covers keep their names
}

TEST(PanelGrayLevels, MeasuredLevelsMoveThresholdsAndCacheNames) {
  const uint8_t a4[4] = {0, 87, 168, 255};  // EEGO A4 tuned four-gray waveform
  setPanelGrayLevels(a4);
  int value = -1;
  EXPECT_EQ(quantizePanelLevel(90, value), 1);  // a mid-gray cover title stays dark gray
  EXPECT_EQ(value, 87);
  EXPECT_EQ(quantizePanelLevel(43, value), 0);
  EXPECT_EQ(quantizePanelLevel(44, value), 1);
  EXPECT_EQ(quantizePanelLevel(127, value), 1);
  EXPECT_EQ(quantizePanelLevel(128, value), 2);
  EXPECT_EQ(quantizePanelLevel(211, value), 2);
  EXPECT_EQ(quantizePanelLevel(212, value), 3);
  EXPECT_STREQ(panelGrayLevelsTag(), "_lv0057a8ff");
  const uint8_t even[4] = {0, 85, 170, 255};
  setPanelGrayLevels(even);
}
