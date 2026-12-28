#pragma once
#include "xp_ffi.h"
#include "xp_font_registry.h"
#include "xp_ui_reader_chrome.h"
#ifdef __cplusplus
extern "C" {
#endif

// The native painter supplies layout and draws the retained preview.
typedef struct {
  XpUiReaderTheme theme;
  XpUiRect bezel;
  int16_t preview_percent, preview_padding, side_padding, tab_spacing, underline;
  uint8_t full_slot, reserved;
} XpUiTextLayout;
#define XP_UI_TEXT_PREVIEW 0x80000020u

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
// What a recorded preview reads from the settings. The arena, its size and its key belong to the
// visit. Rust replaces the arena when the key changes, and an invisible text area keeps it.
typedef struct {
  uint8_t** arena;
  size_t* size;
  XpUiTextPreviewKey* cached;
  const XpParaAllocator* allocator;
  int32_t language;
  uint8_t spacing;
  bool sd, prewarm;
} XpUiTextSample;
// Fills the measured dimensions and compression in key. Returns the font height.
int32_t xp_ui_text_preview_geometry(XpUiRect bounds, int16_t padding, int16_t label_gap, int32_t label_font,
                                    const XpLoadedFonts*, uint8_t spacing, bool sd, XpUiTextPreviewKey* key,
                                    XpUiTextPreviewGeometry*);
// Consumes the previous array (null on first use). Returns it on a cache hit,
// a replacement on success or null on failure. Release with delete[]. The
// allocator must supply zeroed new[] bytes. Other inputs borrow for the call.
uint8_t* xp_ui_text_preview_pack(const XpUiTextPreviewKey*, const XpUiTextPreviewGeometry*, int32_t line_height,
                                 const XpLoadedFonts*, const XpParaAllocator*, const char* text, int32_t language,
                                 bool prewarm, const XpUiTextPreviewKey* cached, uint8_t* previous, size_t* size);
#ifdef __cplusplus
}
#endif
