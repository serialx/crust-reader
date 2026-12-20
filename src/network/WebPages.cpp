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

// Shared compressed bytes, in the order used by web/server/device.rs.
struct WebPageBytes {
  XpWebText bytes;
  XpWebText etag;
  const char* mime;
};
extern "C" const WebPageBytes XP_WEB_PAGES[] = {
    {{reinterpret_cast<const uint8_t*>(HomePageHtml), sizeof(HomePageHtml)},
     {reinterpret_cast<const uint8_t*>(HomePageHtmlETag), std::char_traits<char>::length(HomePageHtmlETag)},
     "text/html"},
    {{reinterpret_cast<const uint8_t*>(FilesPageHtml), sizeof(FilesPageHtml)},
     {reinterpret_cast<const uint8_t*>(FilesPageHtmlETag), std::char_traits<char>::length(FilesPageHtmlETag)},
     "text/html"},
    {{reinterpret_cast<const uint8_t*>(jszip_minJs), sizeof(jszip_minJs)},
     {reinterpret_cast<const uint8_t*>(jszip_minJsETag), std::char_traits<char>::length(jszip_minJsETag)},
     "application/javascript"},
    {{reinterpret_cast<const uint8_t*>(webCss), sizeof(webCss)},
     {reinterpret_cast<const uint8_t*>(webCssETag), std::char_traits<char>::length(webCssETag)},
     "text/css"},
    {{reinterpret_cast<const uint8_t*>(iconsSvg), sizeof(iconsSvg)},
     {reinterpret_cast<const uint8_t*>(iconsSvgETag), std::char_traits<char>::length(iconsSvgETag)},
     "image/svg+xml"},
    {{reinterpret_cast<const uint8_t*>(crosspoint_iconSvg), sizeof(crosspoint_iconSvg)},
     {reinterpret_cast<const uint8_t*>(crosspoint_iconSvgETag), std::char_traits<char>::length(crosspoint_iconSvgETag)},
     "image/svg+xml"},
    {{reinterpret_cast<const uint8_t*>(epub_optimizerJs), sizeof(epub_optimizerJs)},
     {reinterpret_cast<const uint8_t*>(epub_optimizerJsETag), std::char_traits<char>::length(epub_optimizerJsETag)},
     "application/javascript"},
    {{reinterpret_cast<const uint8_t*>(plugin_hostJs), sizeof(plugin_hostJs)},
     {reinterpret_cast<const uint8_t*>(plugin_hostJsETag), std::char_traits<char>::length(plugin_hostJsETag)},
     "application/javascript"},
    {{reinterpret_cast<const uint8_t*>(PluginsPageHtml), sizeof(PluginsPageHtml)},
     {reinterpret_cast<const uint8_t*>(PluginsPageHtmlETag), std::char_traits<char>::length(PluginsPageHtmlETag)},
     "text/html"},
    {{reinterpret_cast<const uint8_t*>(SettingsPageHtml), sizeof(SettingsPageHtml)},
     {reinterpret_cast<const uint8_t*>(SettingsPageHtmlETag), std::char_traits<char>::length(SettingsPageHtmlETag)},
     "text/html"},
    {{reinterpret_cast<const uint8_t*>(FontsPageHtml), sizeof(FontsPageHtml)},
     {reinterpret_cast<const uint8_t*>(FontsPageHtmlETag), std::char_traits<char>::length(FontsPageHtmlETag)},
     "text/html"},
    {{reinterpret_cast<const uint8_t*>(RunnerPageHtml), sizeof(RunnerPageHtml)},
     {reinterpret_cast<const uint8_t*>(RunnerPageHtmlETag), std::char_traits<char>::length(RunnerPageHtmlETag)},
     "text/html"},
};
