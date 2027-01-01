// Only the read-only network measurement image calls these two entry points.
// The normal application owns saved credentials, redirects and range retries.
#include <xp_network_owner.h>
#include <xp_sleep_network.h>

#include "network/HttpTransfer.h"

extern "C" bool board_probe_join() {
  const auto& p = XP_WIFI_PHYSICAL;
  const XpSleepRadio radio{
      .connected = board_connected,
      .battery = [](uint16_t*) { return false; },
      .station = p.station_mode,
      .scan = []() -> int16_t {
        XP_WIFI_PHYSICAL.scan_begin();
        const uint32_t start = board_millis();
        while (board_millis() - start < 15000) {
          auto count = XP_WIFI_PHYSICAL.scan_complete();
          if (count != -1) return int16_t(count);
          board_delay(50);
        }
        return -2;
      },
      .ssid = [](int16_t i, char* out) { XP_WIFI_PHYSICAL.scan_ssid(i, out); },
      .rssi = [](int16_t i) { return XP_WIFI_PHYSICAL.scan_rssi(i); },
      .scan_delete = p.scan_delete,
      .configure = [] {},
      .disconnect = p.disconnect,
      .begin = [](const char* name, const char* key) { XP_WIFI_PHYSICAL.connect(name, key, 1); },
      .millis = board_millis,
      .delay = board_delay,
      .disable_sleep = board_wifi_awake,
      .start_sync = [] {},  // The probe only contacts the local fixture.
      .unreadable = [] {},
      .low = [](uint16_t) {},
      .no_network = [] {},
      .timeout = [] {},
  };
  bool attempted = false;
  return xp_sleep_network_join(&radio, true, &attempted, false);
}

extern "C" uint32_t board_probe_fetch(const char* target, void* context, bool (*sink)(void*, XpHttpBytes)) {
  const std::string url(target), empty;
  const auto blank = httptransfer::nativeText(empty);
  XpHttpConsumerRetireN5N6C2C4B2 consumer{context, 0, [](void*, size_t, XpHttpNativeText*, XpHttpNativeText*) {}, sink,
                                          nullptr};
  httptransfer::ClientStorage client{};
  XpHttpRequestRetireN5N6C2C4B2 req{};
  req.kind = XP_HTTP_TRANSFER_FETCH;
  req.url = httptransfer::nativeText(url);
  req.username = req.password = req.bearer = req.accept = req.accept_language = req.body = req.content_type =
      req.destination = blank;
  req.consumer = &consumer;
  req.client_storage = &client;
  return xp_http_transfer_retire_n5_n6_c2_c4_b2(&req, &httptransfer::leaves());
}
