// 932e8e317 src/activities/network/WifiSelectionPhysical.cpp
void connected() {
#if defined(ENABLE_SERIAL_LOG) && LOG_LEVEL >= 2
              uint8_t connectedBssid[6] = {};
              WiFi.BSSID(connectedBssid);
              LOG_DBG("WIFI", "Connected BSSID: %02x:%02x:%02x:%02x:%02x:%02x, channel: %d, RSSI: %d dBm",
                      static_cast<unsigned>(connectedBssid[0]), static_cast<unsigned>(connectedBssid[1]),
                      static_cast<unsigned>(connectedBssid[2]), static_cast<unsigned>(connectedBssid[3]),
                      static_cast<unsigned>(connectedBssid[4]), static_cast<unsigned>(connectedBssid[5]),
                      WiFi.channel(), WiFi.RSSI());
#endif
}
void WifiPhysical::diagnostic(XpWifiDiagnostic event, XpAppText text, uint32_t bytes) {
  const char* label = text.len ? reinterpret_cast<const char*>(text.data) : "";
  switch (event) {
    case XP_WIFI_LOG_EXIT_START:
      LOG_DBG("WIFI", "Free heap at onExit start: %d bytes", ESP.getFreeHeap());
      break;
    case XP_WIFI_LOG_SCAN_DELETE:
      LOG_DBG("WIFI", "Deleting WiFi scan...");
      break;
    case XP_WIFI_LOG_SCAN_DELETED:
      LOG_DBG("WIFI", "Free heap after scanDelete: %d bytes", ESP.getFreeHeap());
      break;
    case XP_WIFI_LOG_EXIT_END:
      LOG_DBG("WIFI", "Free heap at onExit end: %d bytes", ESP.getFreeHeap());
      break;
    case XP_WIFI_LOG_AUTO_ATTEMPT:
      LOG_DBG("WIFI", "Attempting saved network: %.*s", static_cast<int>(text.len), label);
      break;
    case XP_WIFI_LOG_SAVED:
      LOG_DBG("WiFi", "Using saved password for %.*s, length: %zu", static_cast<int>(text.len), label,
              static_cast<size_t>(bytes));
      break;
    case XP_WIFI_LOG_HIDDEN_SAVED:
      LOG_DBG("WiFi", "Using saved password for hidden network %.*s", static_cast<int>(text.len), label);
      break;
    case XP_WIFI_LOG_CONNECTED:
      LOG_DBG("WIFI", "Connected with saved/open credentials, completing immediately");
      break;
    case XP_WIFI_LOG_AUTO_FAILURE:
      LOG_DBG("WIFI", "Saved network failed: %.*s", static_cast<int>(text.len), label);
      break;
    case XP_WIFI_LOG_MANUAL:
      LOG_DBG("WIFI", "User requested manual network list");
      break;
    case XP_WIFI_LOG_SNAPSHOT_OOM:
      LOG_ERR("WIFI", "Cannot allocate %u snapshot bytes", static_cast<unsigned>(bytes));
      break;
    case XP_WIFI_LOG_SCENE_OOM:
      LOG_ERR("WIFI", "Cannot allocate %u scene bytes", static_cast<unsigned>(bytes));
      break;
    case XP_WIFI_LOG_INVALID_SCENE:
      LOG_ERR("RUI", "Invalid scene in %s", "WifiSelection");
      break;
  }
}
