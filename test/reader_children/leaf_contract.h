#pragma once
#include <xp_epub_session.h>

#ifdef __cplusplus
#include <type_traits>
#define CONTRACT(condition) static_assert(condition)
#define SIGNATURE(field, type) CONTRACT((std::is_same_v<decltype(XpEpubLeaves::field), type>))
#else
#define CONTRACT(condition) _Static_assert(condition, #condition)
#define SIGNATURE(field, type) CONTRACT(_Generic(((XpEpubLeaves*)0)->field, type: 1, default: 0))
#endif

#ifdef XP_SD_FONT_CATALOG
#define CATALOG_LEAF_INDEX(index) \
  ((index) - ((index) >= 29 ? 1 : 0) - ((index) > 80) - ((index) > 154) - ((index) >= 162 ? 4 : 0))
#define CATALOG_NATIVE_LEAF_INDEX(index) (CATALOG_LEAF_INDEX(index) - ((index) > 112 ? 1 : 0) - ((index) > 114 ? 1 : 0))
#else
#define CATALOG_LEAF_INDEX(index) ((index) - ((index) > 80) - ((index) > 154) - ((index) >= 162 ? 4 : 0))
#define CATALOG_NATIVE_LEAF_INDEX(index) CATALOG_LEAF_INDEX(index)
#endif

#ifdef XP_APP_TEST
#define FONT_LEAF_INDEX(index)                                                                              \
  (CATALOG_LEAF_INDEX(index) - ((index) >= 9 ? 3 : 0) - ((index) >= 23 ? 2 : 0) - ((index) > 120 ? 2 : 0) - \
   ((index) > 123 ? 1 : 0) - ((index) > 131 ? 1 : 0))
#else
#define FONT_LEAF_INDEX(index)                                                                                      \
  (CATALOG_NATIVE_LEAF_INDEX(index) - ((index) >= 64 ? 6 : 0) - ((index) >= 90 ? 3 : 0) - ((index) >= 97 ? 1 : 0) - \
   ((index) >= 9 ? 3 : 0) - ((index) >= 23 ? 2 : 0) - ((index) >= 124 ? 1 : 0) - ((index) >= 29 ? 5 : 0) -          \
   ((index) >= 137 ? 1 : 0) - ((index) >= 138 ? 1 : 0) - ((index) > 102 ? 1 : 0) - ((index) > 113 ? 1 : 0) -        \
   ((index) > 115 ? 1 : 0) - ((index) > 124 ? 1 : 0) - ((index) > 120 ? 2 : 0) - ((index) > 100 ? 1 : 0) -          \
   ((index) > 39 ? 1 : 0) - ((index) > 18 ? 1 : 0) - ((index) > 131 ? 1 : 0) - ((index) > 135 ? 1 : 0) -            \
   ((index) > 164 ? 1 : 0) - ((index) > 110 ? 1 : 0) - ((index) > 132 ? 1 : 0) - ((index) > 79 ? 1 : 0) -           \
   ((index) > 133 ? 1 : 0) - ((index) > 158 ? 1 : 0) - ((index) > 71 ? 1 : 0) - ((index) > 13 ? 4 : 0) -            \
   ((index) > 168) - ((index) > 38 ? 9 : 0) - ((index) > 97) - ((index) > 86 ? 6 : 0))
#endif

#ifndef XP_APP_TEST
typedef XpPluginSequence* (*EventCodec)(XpPluginEventStorage*, XpPluginEmitOps*);
typedef void (*EventAppend)(XpPluginAppendStorage*, void*, const XpPluginSubscriber*, XpPluginOps*);
SIGNATURE(event_codec, EventCodec);
SIGNATURE(event_append, EventAppend);
CONTRACT(offsetof(XpEpubLeaves, event_codec) == FONT_LEAF_INDEX(98) * sizeof(void (*)(void)));
CONTRACT(offsetof(XpEpubLeaves, event_append) == FONT_LEAF_INDEX(99) * sizeof(void (*)(void)));
#endif

typedef void (*ChildTheme)(XpUiReaderTheme*, XpUiReaderThemeFacts*, uint8_t);
typedef void (*ChildHeader)(XpUiRect, XpAppText, uint8_t);
typedef void (*ChildFooter)(XpUiRect, const XpAppText*);
typedef bool (*ChildQr)(XpAppText, uint8_t, uint8_t*, size_t);
typedef void (*ChildIcon)(uint32_t, XpUiRect, XpUiRect);
typedef void (*ChildFonts)(void);
typedef void (*ChildPrewarm)(int32_t, const void*, XpEpubChildRowText, uint32_t);

CONTRACT(offsetof(XpEpubLeaves, clipping_physical) == FONT_LEAF_INDEX(162) * sizeof(void (*)(void)));
#ifdef XP_APP_TEST
CONTRACT(sizeof(XpEpubLeaves) == (FONT_LEAF_INDEX(168) - 1) * sizeof(void (*)(void)));
#else
CONTRACT(sizeof(XpEpubLeaves) == (FONT_LEAF_INDEX(170) - 1) * sizeof(void (*)(void)));
CONTRACT(offsetof(XpEpubLeaves, key_platform) == (FONT_LEAF_INDEX(169) - 1) * sizeof(void (*)(void)));
#endif
CONTRACT(offsetof(XpEpubLeaves, child_list_theme) == FONT_LEAF_INDEX(130) * sizeof(void (*)(void)));
#ifdef XP_APP_TEST
CONTRACT(offsetof(XpEpubLeaves, child_header) == FONT_LEAF_INDEX(132) * sizeof(void (*)(void)));
CONTRACT(offsetof(XpEpubLeaves, child_utility_footer) == FONT_LEAF_INDEX(133) * sizeof(void (*)(void)));
#endif
CONTRACT(offsetof(XpEpubLeaves, child_qr_encode) == FONT_LEAF_INDEX(134) * sizeof(void (*)(void)));
#ifdef XP_APP_TEST
CONTRACT(offsetof(XpEpubLeaves, child_toolbar_icon) == FONT_LEAF_INDEX(135) * sizeof(void (*)(void)));
CONTRACT(offsetof(XpEpubLeaves, child_clear_fonts) == FONT_LEAF_INDEX(136) * sizeof(void (*)(void)));
CONTRACT(offsetof(XpEpubLeaves, child_prewarm_rows) == FONT_LEAF_INDEX(137) * sizeof(void (*)(void)));
#endif
SIGNATURE(child_list_theme, ChildTheme);
#ifdef XP_APP_TEST
SIGNATURE(child_header, ChildHeader);
SIGNATURE(child_utility_footer, ChildFooter);
#endif
SIGNATURE(child_qr_encode, ChildQr);
#ifdef XP_APP_TEST
SIGNATURE(child_toolbar_icon, ChildIcon);
SIGNATURE(child_clear_fonts, ChildFonts);
SIGNATURE(child_prewarm_rows, ChildPrewarm);
#endif
SIGNATURE(clipping_physical, const XpClippingPhysical*);

#ifdef XP_APP_TEST
CONTRACT(offsetof(XpEpubLeaves, child_list_icon) == (FONT_LEAF_INDEX(164) - 1) * sizeof(void (*)(void)));
#endif
typedef void (*ChildListBookmark)(uint8_t, XpUiRect, XpUiRect, uint8_t);
#ifdef XP_APP_TEST
SIGNATURE(child_list_icon, ChildListBookmark);
#endif

#undef FONT_LEAF_INDEX
#undef CATALOG_LEAF_INDEX
#undef CATALOG_NATIVE_LEAF_INDEX
#undef SIGNATURE
#undef CONTRACT
