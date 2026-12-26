#pragma once
#include <xp_ffi.h>

// A successful constructor transfers the page to one fixture. Its frozen
// image and edge routines borrow the page until the matching release.
struct ViewerFixture {
  void* page;
  void (*release)(void*);
  bool (*next)(void*, XpGlyphTarget*, uint8_t);
};

extern "C" {
ViewerFixture xp_test_viewer_page(const XpGlyphTarget*, const int32_t*, bool, bool, uint8_t);
bool xp_test_viewer_page_paint(void*, const XpGlyphTarget*, uint8_t, uint32_t* generation = nullptr);
}
