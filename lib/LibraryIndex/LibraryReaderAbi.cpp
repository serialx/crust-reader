#include <xp_ffi.h>

#include "LibraryFormat.h"

namespace library {
uint64_t clixPathHash(const char* data, size_t len) {
  return xp_library_hash(reinterpret_cast<const uint8_t*>(data), len);
}
void layoutSections(ClixHeader& h, uint32_t folders, uint32_t names) { xp_library_layout(&h, folders, names); }
uint32_t recordOffset(const ClixHeader& h, uint16_t n) { return xp_library_offset(&h, n, 0); }
uint32_t authorOrderOffset(const ClixHeader& h, uint16_t n) { return xp_library_offset(&h, n, 1); }
uint32_t arrivalOrderOffset(const ClixHeader& h, uint16_t n) { return xp_library_offset(&h, n, 2); }
ClixValidity validateHeaderStructure(const ClixHeader& h, uint64_t n) {
  return static_cast<ClixValidity>(xp_library_validate(&h, n, 1));
}
ClixValidity validateHeader(const ClixHeader& h, uint64_t n) {
  return static_cast<ClixValidity>(xp_library_validate(&h, n, 0));
}

extern "C" const char* xp_clix_validity(uint8_t);
const char* clixValidityName(ClixValidity v) { return xp_clix_validity(static_cast<uint8_t>(v)); }
}  // namespace library
