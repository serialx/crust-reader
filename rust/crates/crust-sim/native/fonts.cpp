#include <BuiltinFontIds.h>
#include <xp_font_registry.h>
#include <xp_sd_physical.h>

#include <atomic>

#include "boot.h"

extern "C" uint8_t* xp_native_sd_allocate(size_t bytes, uint8_t domain) {
  call(__func__);
  if (domain != XP_SD_REQUIRED) unserved(__func__);
  return new uint8_t[bytes];
}
extern "C" void xp_native_sd_free(uint8_t* data, bool resident) {
  call(__func__);
  if (resident) unserved(__func__);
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
      unserved(__func__);
  }
}
void discoverFonts(XpLoadedFonts& fonts) {
  XpSdSettings request{reinterpret_cast<char*>(settings + Field::sdFontFamilyName),
                       settings + Field::fontPointSize,
                       {SMALL_FONT_ID, UI_10_FONT_ID, UI_12_FONT_ID},
                       false};
  XpSdContinuation token{};
  call("xp_sd_fonts_begin");
  if (xp_sd_fonts_begin(&fonts, &request, &token) != XP_SD_COMPLETE) unserved("fontEffect");
  call("xp_sd_bind_ui");
  xp_sd_bind_ui(&fonts, reinterpret_cast<char*>(settings + Field::uiFontFamilyName), request.ui);
}
