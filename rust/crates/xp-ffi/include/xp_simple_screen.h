#pragma once
#include "xp_page_paint.h"
#include "xp_ui.h"

#ifdef __cplusplus
extern "C" {
#endif

typedef struct XpHeaderSlots XpHeaderSlots;
XpHeaderSlots* xp_ui_header_slots(XpUiPlan*, XpUiRect bounds, XpGlyphClip, uint8_t orientation, size_t workspace);
uint16_t xp_ui_header_begin(XpUiPlan*, const XpHeaderSlots*, uint32_t key);
bool xp_ui_header_finish(XpUiPlan*, const XpHeaderSlots*);

typedef uint8_t XpSimpleScreen;
// The numbers of SimpleScreen in app/scene.rs. The other numbers belong to screens that Rust records.
enum {
  XP_SIMPLE_KEYBOARD,
  XP_SIMPLE_SETTINGS_ROOT,
  XP_SIMPLE_NETWORK_MODES,
  XP_SIMPLE_DIALOG,
  XP_SIMPLE_SPLASH = 9,
  XP_SIMPLE_CRASH,
  XP_SIMPLE_KOREADER,
};

typedef struct {
  uint32_t header, footer;
  XpPageTarget* target;
} XpSimpleChrome;

// A successful capture is released before publication. Scene and title are borrowed for that call.
void* xp_native_simple_screen(XpSimpleScreen screen, const char* keyboardTitle, const XpUiScene* scene,
                              XpSimpleChrome* out);
void xp_native_simple_chrome(void* context, const XpUiCommand* command, XpUiRect clip);
void xp_native_simple_release(void* context);
#if defined(XP_FBF_COMPARE) && XP_FBF_COMPARE
// First bind scratch to collect text. Subsequent calls bind physical bands after a complete preparation.
uint8_t xp_native_simple_next_band(void* context, bool prepareText);
#endif

#ifdef __cplusplus
}
#endif
