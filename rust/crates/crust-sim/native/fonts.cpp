#include <atomic>
// Use the unpacked built-ins from main.cpp. Registration retains the address
// of each pointer cell, so neither the cells nor their font tables may move.
#include <BuiltinFontIds.h>
#include <builtinFonts/all.h>
#include <xp_font_registry.h>
#include <xp_sd_physical.h>

#include "boot.h"

namespace {
struct Family {
  int32_t id;
  uint16_t points;
  const void* styles[4];
};
const Family builtins[] = {
    {NOTOSANS_14_FONT_ID, 14, {&notosans_14_regular, &notosans_14_bold, &notosans_14_italic, &notosans_14_bolditalic}},
    {NOTOSANS_12_FONT_ID, 12, {&notosans_12_regular, &notosans_12_bold, &notosans_12_italic, &notosans_12_bolditalic}},
    {NOTOSANS_16_FONT_ID, 16, {&notosans_16_regular, &notosans_16_bold, &notosans_16_italic, &notosans_16_bolditalic}},
    {NOTOSANS_18_FONT_ID, 18, {&notosans_18_regular, &notosans_18_bold, &notosans_18_italic, &notosans_18_bolditalic}},
    {UI_10_FONT_ID, 10, {&ubuntu_10_regular, &ubuntu_10_bold}},
    {UI_12_FONT_ID, 12, {&ubuntu_12_regular, &ubuntu_12_bold}},
    {SMALL_FONT_ID, 8, {&ubuntu_8_regular}}};
}  // namespace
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
void discoverFonts(XpLoadedFonts& fonts, std::atomic<uint32_t>& generation) {
  for (const auto& family : builtins) {
    XpRegisteredFont font{family.id, {}, 0, family.points};
    for (unsigned i = 0; i < 4; i++)
      if (family.styles[i]) font.slots[i] = &family.styles[i];
    ++generation;
    call("xp_font_registry_update");
    check(xp_font_registry_update(&fonts, XP_FONT_REGISTER, &font), "builtin font");
  }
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
