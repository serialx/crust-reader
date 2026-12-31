#include <BuiltinFontIds.h>
#include <xp_font_registry.h>
#include <xp_sd_physical.h>

#include <atomic>

#include "boot.h"

extern "C" uint8_t* xp_native_sd_allocate(size_t bytes, uint8_t domain) {
  call(__func__);
  if (domain == XP_SD_RESIDENT || domain == XP_SD_INTERNAL) return new (std::nothrow) uint8_t[bytes];
  if (domain == XP_SD_PSRAM_ONLY) return nullptr;
  if (domain != XP_SD_REQUIRED) unserved(__func__);
  return new uint8_t[bytes];
}
extern "C" void xp_native_sd_free(uint8_t* data, bool resident) {
  call(__func__);
  (void)resident;
  delete[] data;
}
extern "C" void xp_native_sd_diagnostic(const char* path, uint32_t event, const uint32_t* a, uint32_t, uint32_t, bool,
                                        const char*) {
  call(__func__);
  switch (event) {
    case 0x401:
      std::printf("log fonts directory missing %s\n", path);
      break;
    case 0x40a:
      std::printf("log catalog families %u\n", a[0]);
      break;
    case 0x502:
      std::printf("log SD fonts ready %u\n", a[0]);
      break;
    default:
      std::printf("log SD font event %x\n", event);
  }
}

extern "C" void kit_xp_native_shape_log(uint32_t, const uint32_t*);
extern "C" void xp_native_shape_log(uint32_t event, const uint32_t* values) {
  kit_xp_native_shape_log(event, values);
  // Scale, glyph count and sharing are portable. Allocation sizes depend on pointer width.
  if (event == 0) {
    std::printf("shape face %u %u %u\n", values[0], values[1], values[2]);
  } else {
    std::printf("shape error %u\n", event);
  }
}
