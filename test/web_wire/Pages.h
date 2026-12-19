#pragma once
#include <xp_web.h>

#include "Assets.inc"

static String text(XpWebText value) { return String(bytes(value.data, value.len)); }
static WebServer& current(void* context) { return *static_cast<WebServer*>(context); }

// Bind the real page owner. Any unexpected operation on this transport fails the test.
static bool page(WebServer& server, std::string_view name) {
  static const XpWebServices services{
      .argument = [](void*, const char* key) -> XpWebText {
        assert(!key);
        return {};
      },
      .send = [](void* ctx, uint16_t code, const char* type,
                 XpWebText body) { current(ctx).send(code, type, text(body)); },
      .header = [](void* ctx, const char* key, XpWebText value) { current(ctx).sendHeader(key, text(value)); },
      .chunk = [](void*, XpWebText) { abort(); },
      .length = [](void*, size_t) { abort(); },
      .io = [](void*, uint32_t, uint32_t, const char*, uint8_t*, size_t) -> size_t { abort(); },
      .sensitive = [](void*, const char*) -> bool { abort(); },
      .book = [](void*, uint32_t, const char*, const char*) -> bool { abort(); },
      .buffer = [](void*, bool) -> uint8_t* { abort(); },
      .watchdog = [](void*) { abort(); },
      .yield = [](void*) { abort(); },
      .flags = [](void*) -> uint32_t { return 0; },
      .diagnostic = [](void*, uint32_t, XpWebText, XpWebText) {},
      .memory_error = [](void*) -> const char* { abort(); }};
  static constexpr std::string_view names[] = {
      "Root",     "FileList",          "Jszip",          "PageCss",    "PageIcons",
      "PageIcon", "PageEpubOptimizer", "PagePluginHost", "PagePlugins"};
  for (size_t i = 0; i < std::size(names); ++i) {
    if (name != names[i]) continue;
    xp_web_page(&server, &services, assets, std::size(assets), static_cast<XpWebPage>(i));
    return true;
  }
  return false;
}
