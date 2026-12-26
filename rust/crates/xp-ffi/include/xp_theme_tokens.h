#pragma once
#include <stdbool.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

// Scalars from this publication only. The two SDK token slots never leave C++.
typedef struct {
  int16_t space_xs, space_sm, space_md, space_lg;
  int16_t min_touch_size, row_height;
  int16_t gap, inset, padding;
  uint8_t radius, selection;
  bool bold;
  uint8_t control_radius;
} XpThemeTokens;

XpThemeTokens xp_native_theme_tokens(int16_t body);

#ifdef __cplusplus
}
#endif
