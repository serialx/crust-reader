#pragma once

#include <xp_ffi.h>

#include <cassert>
#include <string_view>

extern "C" void xp_test_koreader_roundtrip(void*, const XpSyncPosition*,
                                           void (*)(XpSyncSpan, float, const XpSyncPosition*));

static void checkSyncRoundTrip(void* owner) {
  XpSyncPosition local{};
  local.pages = 3;
  local.page = 1;
  local.offset = 3;
  local.has_offset = 1;
  xp_test_koreader_roundtrip(owner, &local, [](XpSyncSpan path, float percentage, const XpSyncPosition* mapped) {
    const std::string_view xpath(reinterpret_cast<const char*>(path.data), path.len);
    assert(xpath.starts_with("/body/DocFragment[1]/body") && percentage == .5f);
    assert(mapped->spine == 0 && mapped->has_offset && mapped->offset == 3);
  });
}
