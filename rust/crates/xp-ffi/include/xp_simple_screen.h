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
enum {
  XP_SIMPLE_KEYBOARD,
  XP_SIMPLE_SETTINGS_ROOT,
  XP_SIMPLE_NETWORK_MODES,
  XP_SIMPLE_DIALOG,
  XP_SIMPLE_WIFI,
  XP_SIMPLE_QR,
  XP_SIMPLE_PERCENT,
  XP_SIMPLE_READER_LIST,
  XP_SIMPLE_MESSAGE,
  XP_SIMPLE_SPLASH,
  XP_SIMPLE_CRASH,
  XP_SIMPLE_KOREADER,
  XP_SIMPLE_TEXT_SETTINGS,
  XP_SIMPLE_VIEWER,
  XP_SIMPLE_PAINTED_LIST,
  XP_SIMPLE_XTC_ERROR,
  XP_SIMPLE_XTC_CHAPTERS,
  XP_SIMPLE_DETAILS,
  XP_SIMPLE_TRANSFER,
  XP_SIMPLE_UPDATE,
};

typedef struct {
  uint32_t header, footer;
  XpPageTarget* target;
} XpSimpleChrome;

struct HeaderSample;
struct DetachedRows;
struct PresentationRows;
#ifdef __cplusplus
typedef void (*XpReaderListVisit)(void*, PresentationRows&);
#else
typedef void (*XpReaderListVisit)(void*, struct PresentationRows*);
#endif
// Update-local scratch. Only cuts in the published chapter handles survive a move.
typedef struct XpChapterCuts {
  uint32_t generation, first;
  int32_t font;
  int16_t width;
  uint8_t style, stride;
  uint16_t lengths[24];
} XpChapterCuts;
typedef struct {
  const char* (*text)(void*, uint32_t);
  const struct HeaderSample* frozen;
  struct HeaderSample* observed;
  uint8_t kind;
  uint8_t flags;
  void* storage;
  bool (*replay)(void*, XpReaderListVisit, void*, struct DetachedRows*, bool);
  void* delivery;
  uint16_t overlay_count;
  XpChapterCuts* cuts;
} XpReaderListResources;
// Labels borrowed for one synchronous visit, copy or preparation.
typedef struct {
  const char* (*text)(void*, uint32_t);
  void* owner;
  void* header;  // Library only
  uint8_t kind;
  uint8_t flags;
  bool overlay;
  bool repeat;
} XpReaderListLabels;
// One borrowed visit or copy. The receipt starts the retained record. The Rust
// record itself owns the labels. A direct loan installs no frame.
// Without visit and out, context receives the checked frame for xp_native_reader_list_finish.
typedef struct {
  const void* receipt;
  XpReaderListVisit visit;
  void* context;
  struct DetachedRows* out;
  XpReaderListLabels labels;
} XpReaderListDelivery;
enum { XP_READER_LIST_KIND = 52 };
// Take the frame of a kept list, add the popups of its receipt and copy the rows. A null out drops it.
bool xp_native_reader_list_finish(void* frame, struct DetachedRows* out);

// Text Settings supplies its own frame loan in operands and releases it after refresh.
// Other screens borrow scene arrays through release and freeze their resources.
void* xp_native_simple_band_prepare(XpSimpleScreen screen, const void* value, size_t length, const XpUiScene* scene,
                                    const XpUiPaint* resources, void* keyboard);
void xp_native_simple_band_release(void* owner);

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
