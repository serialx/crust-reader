#pragma once

#include <xp_app.h>

#ifdef XP_APP_TEST
struct BookmarkPorts {
  void* context;
  bool (*save)(void*, XpAppText);
};
#endif

extern "C" bool xp_bookmark_digest(XpAppText xpath, uint8_t* out);
