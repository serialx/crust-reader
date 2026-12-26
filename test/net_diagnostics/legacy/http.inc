// 932e8e317 src/network/HttpTransfer.cpp
void diagnostic(XpHttpDiagnostic event, XpHttpBytes url, XpHttpBytes destination, size_t a, size_t b) {
  const auto* source = reinterpret_cast<const char*>(url.data);
  const auto* path = reinterpret_cast<const char*>(destination.data);
  switch (event) {
    case XP_HTTP_LOG_FETCHING:
      LOG_DBG("HTTP", "Fetching: %s", source);
      break;
    case XP_HTTP_LOG_DOWNLOADING:
      LOG_DBG("HTTP", "Downloading: %s -> %s", source, path);
      break;
    case XP_HTTP_LOG_POST_DOWNLOAD:
      LOG_DBG("HTTP", "POST download: %s -> %s", source, path);
      break;
    case XP_HTTP_LOG_GET_HEAP:
      LOG_DBG("HTTP", "wolfSSL GET: %s (heap %u, max block %u)", source, (unsigned)ESP.getFreeHeap(),
              (unsigned)ESP.getMaxAllocHeap());
      break;
    case XP_HTTP_LOG_GET:
      LOG_DBG("HTTP", "wolfSSL GET: %s", source);
      break;
    case XP_HTTP_LOG_POST:
      LOG_DBG("HTTP", "wolfSSL POST: %s", source);
      break;
    case XP_HTTP_LOG_BAD_URL:
      LOG_ERR("HTTP", "bad URL: %s", source);
      break;
    case XP_HTTP_LOG_UNAUTHORIZED:
      LOG_ERR("HTTP", "wolfSSL request unauthorized: status %d: %s", (int)a, source);
      break;
    case XP_HTTP_LOG_FAILED:
      LOG_ERR("HTTP", "wolfSSL request failed: status %d: %s", (int)a, source);
      break;
    case XP_HTTP_LOG_INCOMPLETE:
      LOG_ERR("HTTP", "wolfSSL incomplete: got %zu of %zu bytes", a, b);
      break;
    case XP_HTTP_LOG_OPEN_FAILED:
      LOG_ERR("HTTP", "Failed to open file for writing");
      break;
    case XP_HTTP_LOG_POST_FAILED:
      LOG_ERR("HTTP", "POST failed: status %d: %s", (int)a, source);
      break;
    case XP_HTTP_LOG_EMPTY:
      LOG_ERR("HTTP", "no data received");
      break;
    case XP_HTTP_LOG_POST_INCOMPLETE:
      LOG_ERR("HTTP", "POST response incomplete: %zu of %zu bytes", a, b);
      break;
    case XP_HTTP_LOG_REPLACE_FAILED:
      LOG_ERR("HTTP", "Failed to move download into place: %s", path);
      break;
    case XP_HTTP_LOG_DOWNLOADED:
      LOG_DBG("HTTP", "Downloaded %zu bytes", a);
      break;
    case XP_HTTP_LOG_GUARD_ENTER_FAILED:
      LOG_ERR("WIFI", "Failed to disable WiFi power-save: %d", (int)a);
      break;
    case XP_HTTP_LOG_GUARD_RESTORE_FAILED:
      LOG_ERR("WIFI", "Failed to restore WiFi power-save: %d", (int)a);
      break;
  }
}
