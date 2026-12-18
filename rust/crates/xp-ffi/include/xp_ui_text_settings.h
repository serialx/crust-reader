#pragma once
#include "xp_ffi.h"
#include "xp_font_registry.h"
#include "xp_ui_reader_chrome.h"
#ifdef __cplusplus
extern "C" {
#endif

// Private text-settings family. Descriptors are aligned, disjoint and borrowed
// for the synchronous call. Resources stay immutable through scene painting.
typedef struct {
  XpUiListState tabs[4];
  uint32_t last_repeat;
  uint16_t font_count, size_count;
  int32_t family, size;
  uint8_t tab, started_on_tabs, language, publisher_enabled;
} XpUiTextState;
typedef struct {
  XpUiReaderTheme theme;
  XpUiRect bezel;
  int16_t preview_percent, preview_padding, side_padding, tab_spacing, underline;
  uint8_t full_slot, reserved;
} XpUiTextLayout;
// Field order: line, word, character, paragraph gap, indent, alignment, margin,
// focus, hyphenation, embedded style, antialiasing. Values use SETTINGS encoding.
typedef enum {
  XP_UI_TEXT_LINE,
  XP_UI_TEXT_WORD,
  XP_UI_TEXT_CHARACTER,
  XP_UI_TEXT_PARAGRAPH_GAP,
  XP_UI_TEXT_INDENT,
  XP_UI_TEXT_ALIGNMENT,
  XP_UI_TEXT_MARGIN,
  XP_UI_TEXT_FOCUS,
  XP_UI_TEXT_HYPHENATION,
  XP_UI_TEXT_EMBEDDED,
  XP_UI_TEXT_ANTIALIASING,
  XP_UI_TEXT_FIELD_COUNT
} XpUiTextField;
typedef struct {
  uint8_t fields[XP_UI_TEXT_FIELD_COUNT];
} XpUiTextValues;
typedef struct {
  int32_t value;
  uint8_t kind, field, count, selected;
} XpUiTextEdit;
enum {
  XP_UI_TEXT_FAMILY = 4,
  XP_UI_TEXT_SIZE = 5,
  XP_UI_TEXT_SAVE = 6,
  XP_UI_TEXT_OPTIONS = 7,
  XP_UI_TEXT_PUBLISHER = 8
};
#define XP_UI_TEXT_PREVIEW 0x80000020u
#define XP_UI_TEXT_TAB_BASE 0x80000030u
void xp_ui_text_init(XpUiTextState*, uint8_t tab, int32_t family, int32_t size, uint16_t fonts, uint16_t sizes,
                     uint8_t language);
XpUiInterest xp_ui_text_interest(const XpUiTextState*, uint32_t now);
XpUiEffect xp_ui_text_update(XpUiTextState*, const XpUiInput*);
void xp_ui_text_publish(XpUiTextState*, const XpUiTextState*, int32_t consumed_scroll, XpUiReaderHitLayout* published,
                        const XpUiReaderHitLayout* next);
// INVALID=0, OK=1, CAPACITY=2; output descriptors unchanged on failure.
uint8_t xp_ui_text_view(const XpUiTextState*, const XpUiTextLayout*, const XpUiReaderRows*, const XpUiBuffer*,
                        XpUiTextState*, XpUiScene*, XpUiReaderHitLayout*);
XpUiTextEdit xp_ui_text_edit(const XpUiTextState*, int32_t row, const XpUiTextValues*);
// Commit only after activation or popup confirmation, outside the model/render locks.
// Pass the matching SETTINGS byte, or null for a font already applied by the renderer host.
// A failed write leaves the selection active.
bool xp_ui_text_commit(XpUiTextEdit edit, uint8_t* setting, uint8_t selected);
// kind: tab=0, layout label=1, style label=2, layout value=3, option=4,
// Confirm hint=5. Numeric strings use the caller's >=16-byte scratch buffer.
// Translated labels borrow the existing generated Rust i18n tables.
const char* xp_ui_text_label(uint8_t language, uint8_t kind, uint8_t index, uint8_t value, char* scratch,
                             uint16_t capacity);

typedef struct {
  int32_t font_id, point_size, margin, width, height;
  float compression;
  uint8_t alignment, paragraph_gap, indent;
  int8_t tracking;
  uint8_t word_spacing, focus, hyphenation, reserved;
} XpUiTextPreviewKey;
typedef struct {
  XpUiRect caption, text;
  int32_t advance, gap;
  uint8_t caption_visible, text_visible, reserved[2];
} XpUiTextPreviewGeometry;
// The renderer borrows these callbacks only during collection and recording.
// An invisible text area keeps the previous allocation without painting it.
typedef struct {
  XpUiTextPreviewKey* key;
  XpUiTextPreviewGeometry* geometry;
  XpUiTextPreviewKey* cached;
  uint8_t* arena;
  size_t* size;
  const XpLoadedFonts* fonts;
  const XpParaAllocator* allocator;
  int32_t language, label_font;
  int16_t padding, gap;
  uint8_t spacing;
  bool sd, prewarm;
} XpUiTextSample;
typedef struct {
  uint8_t* (*layout)(XpUiTextSample*, XpUiRect);
  bool (*record)(const XpUiTextPreviewKey*, const XpUiTextPreviewGeometry*, const uint8_t*, size_t, XpUiPlan*, XpUiRect,
                 uint8_t, void*, bool (*caption)(void*));
} XpUiTextPreviewOps;
// Settings retains its native launch until the last activity adapter retires.
// One aligned slot lives inside that activity until exit.
typedef struct {
  uintptr_t words[576];
} XpTextOwner;
bool xp_text_enter(XpTextOwner*, uint8_t tab);
bool xp_text_input(XpTextOwner*, const XpUiInput*);
void xp_text_render(XpTextOwner*);
void xp_text_release(XpTextOwner*);
// Fills the measured dimensions and compression in key. Returns the font height.
int32_t xp_ui_text_preview_geometry(XpUiRect bounds, int16_t padding, int16_t label_gap, int32_t label_font,
                                    const XpLoadedFonts*, uint8_t spacing, bool sd, XpUiTextPreviewKey* key,
                                    XpUiTextPreviewGeometry*);
#ifdef XP_APP_TEST
uint8_t xp_ui_text_preview_same(const XpUiTextPreviewKey*, const XpUiTextPreviewKey*);
#endif
// Consumes the previous array (null on first use). Returns it on a cache hit,
// a replacement on success or null on failure. Release with delete[]. The
// allocator must supply zeroed new[] bytes. Other inputs borrow for the call.
uint8_t* xp_ui_text_preview_pack(const XpUiTextPreviewKey*, const XpUiTextPreviewGeometry*, int32_t line_height,
                                 const XpLoadedFonts*, const XpParaAllocator*, const char* text, int32_t language,
                                 bool prewarm, const XpUiTextPreviewKey* cached, uint8_t* previous, size_t* size);
#ifdef __cplusplus
}
#endif
