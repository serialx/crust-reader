#pragma once
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif
// Button IDs in physical order and configured IDs for Back, Confirm, Left and Right.
typedef struct {
  int32_t regular, small;
  uint8_t buttons[4], roles[4];
  uint8_t theme, height, follow, prepared, replaying;
} XpButtonHintFacts;

typedef struct {
  void (*sample)(const void* renderer, XpButtonHintFacts* out);
} XpButtonHints;
extern const XpButtonHints XP_BUTTON_HINTS;
#ifdef __cplusplus
}
#endif
