#pragma once
#include "xp_ui.h"

#ifdef __cplusplus
extern "C" {
#endif

// Private reader family ABI. All descriptors and row strings are borrowed for
// the call; scene resources remain immutable through painting/publication.
typedef enum {
  XP_UI_READER_CHAPTERS,
  XP_UI_READER_MENU,
  XP_UI_READER_BOOKMARKS,
  XP_UI_READER_CLIPPINGS,
  XP_UI_READER_END,
  XP_UI_READER_PANEL
} XpUiReaderListKind;

typedef struct {
  XpUiListState list;
  int32_t revealed;
  uint8_t long_press_consumed, reserved[3];
} XpUiReaderListState;

typedef struct {
  XpUiRect screen, safe;
  int32_t body_font, small_font, title_font, fixed_title_font, help_font;
  int16_t row_min, row_gap, row_inset, row_padding, scroll_width;
  int16_t top_padding, header_height, spacing, tab_height, header_padding;
  int16_t space_sm, space_md, space_lg;
  uint8_t row_radius, selection, scroll_left, title_bold;
  uint8_t control_radius, sheet_radius, touch, orientation;
} XpUiReaderTheme;

// Raw line/font facts accompany sampled geometry and metrics in XpUiReaderTheme.
typedef struct {
  int32_t body_line_height, help_font, bookmark_help_font;
} XpUiReaderThemeFacts;

enum { XP_UI_READER_THEME_LIST = 0, XP_UI_READER_THEME_BOOKMARKS = 1, XP_UI_READER_THEME_TOOLBAR = 2 };
// Synchronous exclusive theme loan; failure leaves theme unchanged.
uint8_t xp_ui_reader_theme_compose(XpUiReaderTheme* theme, const XpUiReaderThemeFacts* facts, uint8_t mode);

typedef struct {
  uint32_t label, subtitle, value, icon;
  uint8_t toggle, checked, reserved[2];
} XpUiReaderRow;

typedef struct {
  void* context;
  // For End with capacity four, omit window, row and text_height together
  // to use the fixed Rust suggestion rows.
  // Prepare the existing bounded row window. No pointer may outlive its owner.
  uint8_t (*window)(void*, uint16_t first, uint16_t requested);
  uint8_t (*row)(void*, uint16_t index, XpUiReaderRow*);
  int32_t (*text_width)(void*, uint32_t handle, int32_t font, uint8_t bold);
  int32_t (*text_height)(void*, uint32_t handle, int32_t font, uint8_t bold, uint8_t lines, int16_t width);
  int32_t (*line_height)(void*, int32_t font);
  uint16_t count, window_capacity;
  uint32_t generation;
} XpUiReaderRows;

typedef struct {
  XpUiRect rect;
  int32_t value;
  uint8_t action, reserved[3];
} XpUiReaderControl;  // 16 B, align 4

typedef struct {
  XpUiRect first_row;
  int32_t first_index;
  int16_t gap;
  uint8_t row_count, row_action;
  int16_t heights[24];
  XpUiReaderControl controls[7];
  uint32_t generation;
  uint8_t control_count, uniform, reserved[2];
} XpUiReaderHitLayout;  // 184 B, align 4; offsets 0,8,12,14,15,16,64,176,180,181,182

enum { XP_UI_READER_VIEW_INVALID = 0, XP_UI_READER_VIEW_OK = 1, XP_UI_READER_VIEW_CAPACITY = 2 };

// Handles outside the row namespace are immutable chrome resource bindings.
#define XP_UI_READER_HEADER 0x80000001u
#define XP_UI_READER_FOOTER 0x80000002u
#define XP_UI_READER_EMPTY 0x80000003u
#define XP_UI_READER_HELP 0x80000004u
#define XP_UI_READER_PROGRESS 0x80000005u
#define XP_UI_READER_TITLE 0x80000006u
#define XP_UI_READER_SUBTITLE 0x80000007u
#define XP_UI_READER_DELETE_ICON 0x80000008u
#define XP_UI_READER_TOOL_CONTENTS 0x80000009u
#define XP_UI_READER_TOOL_TEXT 0x8000000au
#define XP_UI_READER_TOOL_MORE 0x8000000bu
#define XP_UI_READER_TOOL_PREV 0x8000000cu
#define XP_UI_READER_TOOL_NEXT 0x8000000du

// Static square Mask1 assets, MSB first with byte-padded rows. The plan is
// borrowed only during the current locked paint and is null on buffered boards.
typedef struct {
  const uint8_t *bookmark32, *trash24, *toolbar24[5], *settings32[6];
  const uint8_t* (*key_delete28)(void);
  XpUiPlan* (*current_plan)(void);
  const uint8_t* cover32;
} XpReaderIcons;
extern const XpReaderIcons XP_READER_ICONS;
void xp_paint_placeholder(const XpGlyphTarget*, XpUiRect, XpUiPlan*);

#define XP_UI_READER_PANEL_PAGE 0x8000000eu

// Historical host oracles only.
void xp_ui_reader_list_init(XpUiReaderListState*, int32_t selected);
// The common effect IDs retain their meanings. These family effects request
// the existing bookmark/clipping action and deletion resource bindings.
enum { XP_UI_READER_ACTIONS = 4, XP_UI_READER_DELETE = 5 };
// View outputs remain unchanged on INVALID/CAPACITY; scratch commands may change.
// Reader scenes have no hit array: buffer.hits may be null with capacity zero.
uint8_t xp_ui_reader_list_view(const XpUiReaderListState*, uint8_t kind, const XpUiReaderTheme*, const XpUiReaderRows*,
                               const XpUiBuffer*, XpUiReaderListState*, XpUiScene*, XpUiReaderHitLayout*);

uint8_t xp_ui_reader_hit(const XpUiReaderHitLayout*, int16_t x, int16_t y, XpUiInteraction*);
// The list and optional published hits are borrowed only under the end widget lock.
typedef struct {
  XpUiListState* list;
  const XpUiReaderHitLayout* hits;
  uint32_t suppressed, last_held;
  uint16_t count;
  uint8_t suppressed_contact, last_contact, failed, resident, use_press;
} XpUiReaderEndInput;

typedef struct {
  int32_t open_row;  // -1 unless opening a suggestion
  uint8_t action, feedback;
} XpUiReaderEndResult;
// Historical host oracles only.
XpUiReaderEndResult xp_ui_reader_end_update(XpUiReaderEndInput*, const XpUiInput*);

#ifdef __cplusplus
}
#include <stddef.h>
static_assert(sizeof(XpUiReaderControl) == 16);
static_assert(alignof(XpUiReaderControl) == 4);
static_assert(offsetof(XpUiReaderControl, rect) == 0);
static_assert(offsetof(XpUiReaderControl, value) == 8);
static_assert(offsetof(XpUiReaderControl, action) == 12);
static_assert(offsetof(XpUiReaderControl, reserved) == 13);
static_assert(sizeof(XpUiReaderHitLayout) == 184);
static_assert(alignof(XpUiReaderHitLayout) == 4);
static_assert(offsetof(XpUiReaderHitLayout, first_row) == 0);
static_assert(offsetof(XpUiReaderHitLayout, first_index) == 8);
static_assert(offsetof(XpUiReaderHitLayout, gap) == 12);
static_assert(offsetof(XpUiReaderHitLayout, row_count) == 14);
static_assert(offsetof(XpUiReaderHitLayout, row_action) == 15);
static_assert(offsetof(XpUiReaderHitLayout, heights) == 16);
static_assert(offsetof(XpUiReaderHitLayout, controls) == 64);
static_assert(offsetof(XpUiReaderHitLayout, generation) == 176);
static_assert(offsetof(XpUiReaderHitLayout, control_count) == 180);
static_assert(offsetof(XpUiReaderHitLayout, uniform) == 181);
static_assert(offsetof(XpUiReaderHitLayout, reserved) == 182);
// XP_UI_SCROLL must remain the last shared effect ID; keep these family IDs above it.
static_assert(int(XP_UI_READER_ACTIONS) > int(XP_UI_SCROLL));
static_assert(int(XP_UI_READER_DELETE) > int(XP_UI_READER_ACTIONS));
static_assert(sizeof(XpUiReaderListState) == 48);
static_assert(alignof(XpUiReaderListState) == 4);
static_assert(offsetof(XpUiReaderListState, list) == 0);
static_assert(offsetof(XpUiReaderListState, revealed) == 40);
static_assert(offsetof(XpUiReaderListState, long_press_consumed) == 44);
static_assert(offsetof(XpUiReaderListState, reserved) == 45);
static_assert(sizeof(XpUiReaderThemeFacts) == 12);
static_assert(alignof(XpUiReaderThemeFacts) == 4);
static_assert(offsetof(XpUiReaderThemeFacts, body_line_height) == 0);
static_assert(offsetof(XpUiReaderThemeFacts, help_font) == 4);
static_assert(offsetof(XpUiReaderThemeFacts, bookmark_help_font) == 8);
static_assert(sizeof(XpUiReaderTheme) == 72);
static_assert(alignof(XpUiReaderTheme) == 4);
static_assert(offsetof(XpUiReaderTheme, screen) == 0);
static_assert(offsetof(XpUiReaderTheme, safe) == 8);
static_assert(offsetof(XpUiReaderTheme, body_font) == 16);
static_assert(offsetof(XpUiReaderTheme, small_font) == 20);
static_assert(offsetof(XpUiReaderTheme, title_font) == 24);
static_assert(offsetof(XpUiReaderTheme, fixed_title_font) == 28);
static_assert(offsetof(XpUiReaderTheme, help_font) == 32);
static_assert(offsetof(XpUiReaderTheme, row_min) == 36);
static_assert(offsetof(XpUiReaderTheme, row_gap) == 38);
static_assert(offsetof(XpUiReaderTheme, row_inset) == 40);
static_assert(offsetof(XpUiReaderTheme, row_padding) == 42);
static_assert(offsetof(XpUiReaderTheme, scroll_width) == 44);
static_assert(offsetof(XpUiReaderTheme, top_padding) == 46);
static_assert(offsetof(XpUiReaderTheme, header_height) == 48);
static_assert(offsetof(XpUiReaderTheme, spacing) == 50);
static_assert(offsetof(XpUiReaderTheme, tab_height) == 52);
static_assert(offsetof(XpUiReaderTheme, header_padding) == 54);
static_assert(offsetof(XpUiReaderTheme, space_sm) == 56);
static_assert(offsetof(XpUiReaderTheme, space_md) == 58);
static_assert(offsetof(XpUiReaderTheme, space_lg) == 60);
static_assert(offsetof(XpUiReaderTheme, row_radius) == 62);
static_assert(offsetof(XpUiReaderTheme, selection) == 63);
static_assert(offsetof(XpUiReaderTheme, scroll_left) == 64);
static_assert(offsetof(XpUiReaderTheme, title_bold) == 65);
static_assert(offsetof(XpUiReaderTheme, control_radius) == 66);
static_assert(offsetof(XpUiReaderTheme, sheet_radius) == 67);
static_assert(offsetof(XpUiReaderTheme, touch) == 68);
static_assert(offsetof(XpUiReaderTheme, orientation) == 69);
static_assert(sizeof(XpUiReaderRow) == 20);
static_assert(alignof(XpUiReaderRow) == 4);
static_assert(offsetof(XpUiReaderRow, label) == 0);
static_assert(offsetof(XpUiReaderRow, subtitle) == 4);
static_assert(offsetof(XpUiReaderRow, value) == 8);
static_assert(offsetof(XpUiReaderRow, icon) == 12);
static_assert(offsetof(XpUiReaderRow, toggle) == 16);
static_assert(offsetof(XpUiReaderRow, checked) == 17);
static_assert(offsetof(XpUiReaderRow, reserved) == 18);
static_assert(sizeof(XpUiReaderRows) == sizeof(void*) * 6 + 8);
static_assert(alignof(XpUiReaderRows) == alignof(void*));
static_assert(offsetof(XpUiReaderRows, context) == sizeof(void*) * 0);
static_assert(offsetof(XpUiReaderRows, window) == sizeof(void*) * 1);
static_assert(offsetof(XpUiReaderRows, row) == sizeof(void*) * 2);
static_assert(offsetof(XpUiReaderRows, text_width) == sizeof(void*) * 3);
static_assert(offsetof(XpUiReaderRows, text_height) == sizeof(void*) * 4);
static_assert(offsetof(XpUiReaderRows, line_height) == sizeof(void*) * 5);
static_assert(offsetof(XpUiReaderRows, count) == sizeof(void*) * 6 + 0);
static_assert(offsetof(XpUiReaderRows, window_capacity) == sizeof(void*) * 6 + 2);
static_assert(offsetof(XpUiReaderRows, generation) == sizeof(void*) * 6 + 4);
#endif
