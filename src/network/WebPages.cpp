#include <Arduino.h>
#include <xp_web.h>

#include <string>

// ESP32 pgmspace.h defines this marker as empty. Standalone analysis omits the Arduino headers.
#ifndef PROGMEM
#define PROGMEM
#endif

#include "html/FilesPageHtml.generated.h"
#include "html/FontsPageHtml.generated.h"
#include "html/HomePageHtml.generated.h"
#include "html/PluginsPageHtml.generated.h"
#include "html/RunnerPageHtml.generated.h"
#include "html/SettingsPageHtml.generated.h"
#include "html/assets/crosspoint_iconSvg.generated.h"
#include "html/assets/iconsSvg.generated.h"
#include "html/assets/webCss.generated.h"
#include "html/js/epub_optimizerJs.generated.h"
#include "html/js/jszip_minJs.generated.h"
#include "html/js/plugin_hostJs.generated.h"

// Shared compressed bytes, in the order used by web_jobs/request.rs.
struct WebPageBytes {
  XpWebText bytes;
  XpWebText etag;
};

#define WEB_BYTES(name)                                                                        \
  {                                                                                            \
    {reinterpret_cast<const uint8_t*>(name), sizeof(name)}, {                                  \
      reinterpret_cast<const uint8_t*>(name##ETag), std::char_traits<char>::length(name##ETag) \
    }                                                                                          \
  }

extern "C" const WebPageBytes XP_WEB_PAGES[] = {
    WEB_BYTES(HomePageHtml),    WEB_BYTES(FilesPageHtml),      WEB_BYTES(jszip_minJs),      WEB_BYTES(webCss),
    WEB_BYTES(iconsSvg),        WEB_BYTES(crosspoint_iconSvg), WEB_BYTES(epub_optimizerJs), WEB_BYTES(plugin_hostJs),
    WEB_BYTES(PluginsPageHtml), WEB_BYTES(SettingsPageHtml),   WEB_BYTES(FontsPageHtml),    WEB_BYTES(RunnerPageHtml),
};
#undef WEB_BYTES
