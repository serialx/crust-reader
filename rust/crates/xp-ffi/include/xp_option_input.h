#pragma once
#include <stdbool.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif
typedef struct {
  int32_t selected;
  bool highlight, confirm, dismiss, consumed;
} XpOptionDecision;
XpOptionDecision xp_option_buttons(int32_t selected, int32_t count, bool previous, bool next, bool confirm, bool back);
XpOptionDecision xp_option_touch(int32_t selected, bool ready, bool release, bool inside_screen, int32_t option,
                                 bool chrome, int32_t pressed);
int32_t xp_option_window(int32_t first, int32_t selected, int32_t visible, int32_t count, bool follow, int32_t scroll);
#ifdef __cplusplus
}
#endif
