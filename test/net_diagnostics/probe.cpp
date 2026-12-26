// Only artificial inputs are allowed. The runner never prints the transcript.
#include <Logging.h>
#include <xp_http_transfer.h>
#include <xp_network_owner.h>
#include <xp_web.h>

#include <cstdarg>
#include <cstdio>

void logPrintf(const char* level, const char* origin, const char* format, ...) {
  printf("%s/%s ", level, origin);
  va_list args;
  va_start(args, format);
  vprintf(format, args);
  va_end(args);
}

struct Tls {
  String url = "U";
};
Tls& tls(void* p) { return *static_cast<Tls*>(p); }

#ifdef NETD
extern "C" int32_t xp_web_heap() { return ESP.getFreeHeap(); }
extern "C" void marker(unsigned n, unsigned family, unsigned i) { printf("[%u %u %u]", n, family, i); }
#else
using XpPluginSubscriber = struct Subscriber {
  const char* name;
};
struct WifiPhysical {
  static void diagnostic(XpWifiDiagnostic, XpAppText, uint32_t);
};
#include "legacy/event.inc"
#include "legacy/http.inc"
#include "legacy/modes.inc"
#include "legacy/opds.inc"
#include "legacy/radio.inc"
#include "legacy/web.inc"
#include "legacy/wifi.inc"

static void run_case(uint32_t family, uint32_t i, const char* x, const char* y, size_t a, size_t b, size_t c, void* t) {
  const XpWebText p{reinterpret_cast<const uint8_t*>(x), a % 5}, q{reinterpret_cast<const uint8_t*>(y), b % 5};
  const XpPluginSubscriber sub{x};
  switch (family) {
    case 0:
      xp_web_life_log(static_cast<XpWebLifeLog>(i), a);
      break;
    case 1:
      xp_web_file_log(nullptr, i, p, q);
      break;
    case 2:
      xp_web_transfer_log(nullptr, i, p, q, a, b, c);
      break;
    case 3:
      xp_web_config_log(nullptr, i, a, p);
      break;
    case 4:
      xp_web_plugin_log(nullptr, i, p, q);
      break;
    case 5:
      xp_web_fetch_log(t, i, a, b, x, c != 0);
      break;
    case 6:
      xp_web_job_log(nullptr, i, a, p, q);
      break;
    case 7:
      xp_web_font_log(nullptr, i, p, q, a, c != 0);
      break;
    case 8:
      diagnostic(static_cast<XpHttpDiagnostic>(i), {p.data, p.len}, {q.data, q.len}, a, b);
      break;
    case 9:
      WifiPhysical::diagnostic(static_cast<XpWifiDiagnostic>(i), {p.data, p.len}, a);
      break;
    case 10:
      opds(i, x, y, a);
      break;
    case 11:
      xp_web_transport_error(a != 0);
      xp_web_crypto_oom(nullptr, x);
      xp_web_activity_log(x, a);
      xp_event_denied(x, b != 0);
      xp_event_restore_error(x);
      xp_event_finished(&sub, a != 0, b != 0);
      xp_mode_scroll(static_cast<int32_t>(a), b);
      xp_mode_scene_error(c != 0);
      xp_opds_truncated();
      xp_opds_mkdir_failed(x);
      xp_opds_not_epub(a);
      xp_opds_downloading(x, y);
      xp_opds_move_failed(x);
      xp_opds_details_memory();
      xp_opds_cover_heap();
      xp_opds_cover_failed(a);
      xp_opds_tokens_failed(x);
      xp_opds_cache_failed(x);
      xp_opds_cache_checked(x);
      connected();
      break;
  }
}

int main() {
  Tls tls;
  constexpr unsigned limits[] = {27, 17, 24, 12, 3, 3, 5, 15, 18, 13, 19, 1};
  uint32_t state = 73;
  for (unsigned n = 0; n < 24; ++n) {
    state = state * 1664525u + 1013904223u;
    uint32_t a = n == 0 ? 0 : n == 1 ? UINT32_MAX : state;
    uint32_t b = n == 0 ? 0 : n == 1 ? 3 : state >> 7;
    for (unsigned family = 0; family < sizeof(limits) / sizeof(*limits); ++family) {
      for (unsigned i = 0; i < limits[family]; ++i) {
        printf("[%u %u %u]", n, family, i);
        run_case(family, i, "AB%Z", "yxwv", a, b, n % 7, &tls);
      }
    }
  }
}
#endif
