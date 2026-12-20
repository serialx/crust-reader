#pragma once
#include "xp_app.h"
#include "xp_ui_utility.h"
#ifdef __cplusplus
extern "C" {
#endif
enum { XP_DIALOG_DELETE_UNDERLAY = 1 };
enum { XP_DIALOG_CONFIRMATION, XP_DIALOG_INTERVAL, XP_DIALOG_MESSAGE };
typedef struct {
  uint16_t title, format, boundary;
  int32_t initial, minimum, maximum, small_step, large_step;
  uint8_t edge_buttons, reader;
} XpDialogInterval;
// The caller lends every span until the synchronous push returns.
struct XpDialogLaunch {
  uint8_t kind, style, refresh;
  int32_t message_font;
  XpAppText name, heading, body, cancel, confirm;
  XpDialogInterval interval;
};
// Retires with the last native caller that pushes a dialog.
enum { XP_DIALOG_REJECTED, XP_DIALOG_ACCEPTED, XP_DIALOG_UNAVAILABLE };
uint8_t xp_app_dialog_push(const XpDialogLaunch* launch);
// Replay borrows the four terminated labels and fills the caller's scene buffer synchronously.
uint8_t xp_app_confirmation_view(uint8_t selection, const XpUiUtilityFacts*, const char* const labels[4],
                                 const XpUiBuffer*, XpUiScene*);
// Physical leaves retire with Phase 18 native UI drawing.
void xp_dialog_footer(XpUiRect clip, const XpAppText* labels);
void xp_dialog_log(const char* name, uint8_t event, uint32_t bytes);
// Scalar compatibility projection; retires with the last native result receiver.
#ifdef XP_APP_TEST
void xp_dialog_deliver(const XpAppLegacy* legacy, void* parent, uint8_t kind, uint32_t value);
#endif
#ifdef __cplusplus
}
#endif
