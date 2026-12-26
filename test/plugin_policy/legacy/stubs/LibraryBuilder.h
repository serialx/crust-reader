#pragma once
#include <xp_ffi.h>

#include "Oracle.h"
namespace library {
inline const XpLibraryIo* dirtyServices(void*, uint8_t** dirty) {
  static uint8_t fallback;
  static const XpLibraryIo io{nullptr,
                              [](void*, uint8_t op, uint32_t, const uint8_t*, uint8_t*, size_t, uint64_t) -> int64_t {
                                if (op == 1) oracle::record("library-dirty");
                                return 1;
                              },
                              [](void*, uint8_t op, const uint8_t*, const uint8_t*) -> uint8_t { return op != 0; },
                              nullptr};
  if (!dirty) return nullptr;
  *dirty = &fallback;
  return &io;
}
}  // namespace library
