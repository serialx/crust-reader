#pragma once
#include <xp_ffi.h>

#include "Oracle.h"
namespace library {
inline const XpLibraryIo* dirtyServices(void*, uint8_t**) { return nullptr; }
}  // namespace library

extern "C" bool xp_card_exists(const char* p) { return std::string_view(p) == "/.crosspoint"; }
extern "C" bool xp_card_write_open(HalFile*, const char* path) {
  if (std::string_view(path) != "/.crosspoint/library.dirty") std::abort();
  oracle::record("library-dirty");
  return true;
}
extern "C" bool xp_card_close(HalFile*) { return true; }
extern "C" void xp_card_drop(HalFile*) {}
