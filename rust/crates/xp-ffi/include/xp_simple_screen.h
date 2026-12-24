#pragma once
#include "xp_page_paint.h"
#include "xp_ui.h"

#ifdef __cplusplus
extern "C" {
#endif

typedef struct XpStatusGlyphs XpStatusGlyphs;
typedef struct {
  int16_t width, top, height;
} XpStatusInk;
XpStatusGlyphs* xp_ui_status_glyphs(const XpLoadedFonts* fonts, int32_t font);
void xp_ui_status_glyphs_drop(XpStatusGlyphs*);
XpStatusInk xp_ui_status_ink(const XpStatusGlyphs*, const char* value);
void xp_ui_status_draw(const XpStatusGlyphs*, const char* value, const XpGlyphTarget* target, int32_t x, int32_t y);

typedef struct XpHeaderSlots XpHeaderSlots;
XpHeaderSlots* xp_ui_header_slots(XpUiPlan*, XpUiRect bounds, XpGlyphClip, uint8_t orientation, size_t workspace);
uint16_t xp_ui_header_begin(XpUiPlan*, const XpHeaderSlots*, uint32_t key);
bool xp_ui_header_end(XpUiPlan*, uint16_t group);
bool xp_ui_header_finish(XpUiPlan*, const XpHeaderSlots*);
void xp_ui_header_select(XpHeaderSlots*, uint32_t key);
void xp_ui_header_shape(XpHeaderSlots*, const XpUiCommand*);
void xp_ui_header_image(XpHeaderSlots*, const XpPlanImage*);
void xp_ui_header_label(XpHeaderSlots*, const XpStatusGlyphs*, int32_t x, int32_t y, const char* value);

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
