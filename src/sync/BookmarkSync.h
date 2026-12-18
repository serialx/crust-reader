#pragma once

#include <xp_app.h>

struct BookmarkPorts {
  void* context;
  bool (*digest)(XpAppText, uint8_t*);
  size_t (*transfer)(void*, uint64_t cursor, size_t length);
  bool (*save)(void*, XpAppText);
};

extern "C" bool xp_bookmark_digest(XpAppText xpath, uint8_t* out);
