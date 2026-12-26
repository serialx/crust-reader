// 932e8e317 src/network/WebPhysical.cpp
void xp_web_transport_error(bool memory) {
  if (memory) {
    LOG_ERR("WEB", "Out of memory");
  } else {
    LOG_DBG("WEB", "Client disconnected");
  }
}
void xp_web_life_log(XpWebLifeLog event, uint32_t value) {
  switch (event) {
    case XP_WEB_LIFE_LOG_ALREADY_RUNNING: {
      LOG_DBG("WEB", "Web server already running");
      break;
    }
    case XP_WEB_LIFE_LOG_NO_NETWORK: {
      LOG_DBG("WEB", "Cannot start webserver - no valid network (mode=%d, status=%d)", int(value), WiFi.status());
      break;
    }
    case XP_WEB_LIFE_LOG_BEFORE_BEGIN: {
      LOG_DBG("WEB", "[MEM] Free heap before begin: %d bytes", ESP.getFreeHeap());
      break;
    }
    case XP_WEB_LIFE_LOG_NETWORK: {
      LOG_DBG("WEB", "Network mode: %s", value ? "AP" : "STA");
      break;
    }
    case XP_WEB_LIFE_LOG_CREATE_HTTP: {
      LOG_DBG("WEB", "Creating web server on port %d...", 80);
      break;
    }
    case XP_WEB_LIFE_LOG_AFTER_ALLOCATE: {
      LOG_DBG("WEB", "[MEM] Free heap after WebServer allocation: %d bytes", ESP.getFreeHeap());
      break;
    }
    case XP_WEB_LIFE_LOG_HTTP_OOM: {
      LOG_ERR("WEB", "Failed to create WebServer!");
      break;
    }
    case XP_WEB_LIFE_LOG_START_WS: {
      LOG_DBG("WEB", "Starting WebSocket server on port %d...", 81);
      break;
    }
    case XP_WEB_LIFE_LOG_WS_STARTED: {
      LOG_DBG("WEB", "WebSocket server started");
      break;
    }
    case XP_WEB_LIFE_LOG_DISCOVERY: {
      LOG_DBG("WEB", "Discovery UDP %s on port %d", value ? "enabled" : "failed", 8134);
      break;
    }
    case XP_WEB_LIFE_LOG_STARTED: {
      LOG_DBG("WEB", "Web server started on port %d", 80);
      break;
    }
    case XP_WEB_LIFE_LOG_ADDRESSES: {
      const String ipAddr = value ? WiFi.softAPIP().toString() : WiFi.localIP().toString();
      LOG_DBG("WEB", "Access at http://%s/", ipAddr.c_str());
      LOG_DBG("WEB", "WebSocket at ws://%s:%d/", ipAddr.c_str(), 81);
      break;
    }
    case XP_WEB_LIFE_LOG_AFTER_BEGIN: {
      LOG_DBG("WEB", "[MEM] Free heap after server.begin(): %d bytes", ESP.getFreeHeap());
      break;
    }
    case XP_WEB_LIFE_LOG_SUSPENDED: {
      LOG_DBG("WEB", "Transfer services suspended, heap %u, max block %u", (unsigned)ESP.getFreeHeap(),
              (unsigned)ESP.getMaxAllocHeap());
      break;
    }
    case XP_WEB_LIFE_LOG_RESTART_OOM: {
      LOG_ERR("WEB", "OOM: WebSocket server restart");
      break;
    }
    case XP_WEB_LIFE_LOG_RESUMED: {
      LOG_DBG("WEB", "Transfer services resumed, heap %u, max block %u", (unsigned)ESP.getFreeHeap(),
              (unsigned)ESP.getMaxAllocHeap());
      break;
    }
    case XP_WEB_LIFE_LOG_ALREADY_STOPPED: {
      LOG_DBG("WEB", "stop() called but already stopped (running=%d, server=%p)", 0, static_cast<void*>(nullptr));
      break;
    }
    case XP_WEB_LIFE_LOG_STOPPING: {
      LOG_DBG("WEB", "STOP INITIATED - setting running=false first");
      break;
    }
    case XP_WEB_LIFE_LOG_BEFORE_STOP: {
      LOG_DBG("WEB", "[MEM] Free heap before stop: %d bytes", ESP.getFreeHeap());
      break;
    }
    case XP_WEB_LIFE_LOG_WS_STOPPING: {
      LOG_DBG("WEB", "Stopping WebSocket server...");
      break;
    }
    case XP_WEB_LIFE_LOG_WS_STOPPED: {
      LOG_DBG("WEB", "WebSocket server stopped");
      break;
    }
    case XP_WEB_LIFE_LOG_AFTER_STOP: {
      LOG_DBG("WEB", "[MEM] Free heap after server->stop(): %d bytes", ESP.getFreeHeap());
      break;
    }
    case XP_WEB_LIFE_LOG_DELETED: {
      LOG_DBG("WEB", "Web server stopped and deleted");
      break;
    }
    case XP_WEB_LIFE_LOG_AFTER_DELETE: {
      LOG_DBG("WEB", "[MEM] Free heap after delete server: %d bytes", ESP.getFreeHeap());
      break;
    }
    case XP_WEB_LIFE_LOG_FINAL: {
      LOG_DBG("WEB", "[MEM] Free heap final: %d bytes", ESP.getFreeHeap());
      break;
    }
    case XP_WEB_LIFE_LOG_NULL_HTTP: {
      LOG_DBG("WEB", "WARNING: handleClient called with null server!");
      break;
    }
    case XP_WEB_LIFE_LOG_ACTIVE: {
      LOG_DBG("WEB", "handleClient active, server running on port %d", 80);
      break;
    }
  }
}
void xp_web_file_log(void*, uint32_t event, XpWebText a, XpWebText b) {
  const char* x = reinterpret_cast<const char*>(a.data);
  const char* y = reinterpret_cast<const char*>(b.data);
  switch (static_cast<XpWebDiagnostic>(event)) {
    case XP_WEB_LIST_OPEN:
      LOG_DBG("WEB", "Failed to open directory: %.*s", int(a.len), x);
      break;
    case XP_WEB_LIST_NOT_DIR:
      LOG_DBG("WEB", "Not a directory: %.*s", int(a.len), x);
      break;
    case XP_WEB_LIST_SCAN:
      LOG_DBG("WEB", "Scanning files in: %.*s", int(a.len), x);
      break;
    case XP_WEB_LIST_DONE:
      LOG_DBG("WEB", "Served file listing page for path: %.*s", int(a.len), x);
      break;
    case XP_WEB_STREAM_OOM:
      LOG_ERR("WEB", "OOM: %u byte stream buffer", 4096u);
      break;
    case XP_WEB_FOLDER_UNSAFE:
      LOG_DBG("WEB", "Rejected unsafe folder name: %.*s", int(a.len), x);
      break;
    case XP_WEB_FOLDER_PROTECTED:
      LOG_DBG("WEB", "Rejected protected folder name: %.*s", int(a.len), x);
      break;
    case XP_WEB_FOLDER_CREATE:
      LOG_DBG("WEB", "Creating folder: %.*s", int(a.len), x);
      break;
    case XP_WEB_FOLDER_DONE:
      LOG_DBG("WEB", "Folder created successfully: %.*s", int(a.len), x);
      break;
    case XP_WEB_FOLDER_FAILED:
      LOG_DBG("WEB", "Failed to create folder: %.*s", int(a.len), x);
      break;
    case XP_WEB_RENAME_DONE:
      LOG_DBG("WEB", "Renamed file: %.*s -> %.*s", int(a.len), x, int(b.len), y);
      break;
    case XP_WEB_RENAME_FAILED:
      LOG_ERR("WEB", "Failed to rename file: %.*s -> %.*s", int(a.len), x, int(b.len), y);
      break;
    case XP_WEB_MOVE_DONE:
      LOG_DBG("WEB", "Moved file: %.*s -> %.*s", int(a.len), x, int(b.len), y);
      break;
    case XP_WEB_MOVE_FAILED:
      LOG_ERR("WEB", "Failed to move file: %.*s -> %.*s", int(a.len), x, int(b.len), y);
      break;
    case XP_WEB_ROOT_PAGE:
      LOG_DBG("WEB", "Served root page");
      break;
    case XP_WEB_JSZIP_PAGE:
      LOG_DBG("WEB", "Served jszip.min.js");
      break;
    case XP_WEB_OOM:
      LOG_ERR("WEB", "OOM: web file request");
      break;
  }
}
void xp_web_transfer_log(void*, uint32_t event, XpWebText x, XpWebText y, size_t a, size_t b, size_t c) {
  const char* first = x.data ? reinterpret_cast<const char*>(x.data) : "";
  const char* second = reinterpret_cast<const char*>(y.data);
  const float kbps = b > 0 ? (a / 1024.0) / (b / 1000.0) : 0;
  switch (static_cast<XpWebTransferDiagnostic>(event)) {
    case XP_WEB_UPLOAD_STOPPED:
      LOG_DBG("WEB", "[UPLOAD] ERROR: handleUpload called but server not running!");
      break;
    case XP_WEB_UPLOAD_UNSAFE:
      LOG_DBG("WEB", "[UPLOAD] Rejected unsafe filename: %.*s", int(x.len), first);
      break;
    case XP_WEB_UPLOAD_START:
      LOG_DBG("WEB", "[UPLOAD] START: %.*s to path: %.*s", int(x.len), first, int(y.len), second);
      break;
    case XP_WEB_UPLOAD_HEAP:
      LOG_DBG("WEB", "[UPLOAD] Free heap: %d bytes", ESP.getFreeHeap());
      break;
    case XP_WEB_UPLOAD_COLLISION:
      LOG_DBG("WEB", "[UPLOAD] Collision: %.*s", int(x.len), first);
      break;
    case XP_WEB_UPLOAD_OOM:
      LOG_ERR("WEB", "OOM: upload buffer");
      break;
    case XP_WEB_UPLOAD_CREATE_FAILED:
      LOG_DBG("WEB", "[UPLOAD] FAILED to create file: %.*s", int(x.len), first);
      break;
    case XP_WEB_UPLOAD_CREATED:
      LOG_DBG("WEB", "[UPLOAD] File created successfully: %.*s", int(x.len), first);
      break;
    case XP_WEB_UPLOAD_FLUSH_FAILED:
      LOG_DBG("WEB", "[UPLOAD] Buffer flush failed: expected %d, wrote %d", a, b);
      break;
    case XP_WEB_UPLOAD_PROGRESS:
      LOG_DBG("WEB", "[UPLOAD] %d bytes (%.1f KB), %.1f KB/s, %d writes", a, a / 1024.0, kbps, c);
      break;
    case XP_WEB_UPLOAD_COMPLETE:
      LOG_DBG("WEB", "[UPLOAD] Complete: %.*s (%d bytes in %lu ms, avg %.1f KB/s)", int(x.len), first, a,
              static_cast<unsigned long>(b), kbps);
      break;
    case XP_WEB_UPLOAD_DIAGNOSTICS: {
      const float percent = c > 0 ? b * 100.0 / c : 0;
      LOG_DBG("WEB", "[UPLOAD] Diagnostics: %d writes, total write time: %lu ms (%.1f%%)", a,
              static_cast<unsigned long>(b), percent);
      break;
    }
    case XP_WEB_UPLOAD_ABORTED:
      LOG_DBG("WEB", "Upload aborted");
      break;
    case XP_WEB_WS_DISCONNECT:
      LOG_DBG("WS", "Client %u disconnected", unsigned(a));
      break;
    case XP_WEB_WS_CONNECT:
      LOG_DBG("WS", "Client %u connected", unsigned(a));
      break;
    case XP_WEB_WS_TEXT:
      LOG_DBG("WS", "Text from client %u: %.*s", unsigned(a), int(x.len), first);
      break;
    case XP_WEB_WS_UNSAFE:
      LOG_DBG("WS", "START rejected: invalid filename '%.*s'", int(x.len), first);
      break;
    case XP_WEB_WS_BAD_SIZE:
      LOG_DBG("WS", "START rejected: invalid size token '%.*s'", int(x.len), first);
      break;
    case XP_WEB_WS_COLLISION:
      LOG_DBG("WS", "Upload collision: %.*s", int(x.len), first);
      break;
    case XP_WEB_WS_START:
      LOG_DBG("WS", "Starting upload: %.*s (%d bytes) to %.*s", int(x.len), first, a, int(y.len), second);
      break;
    case XP_WEB_WS_EMPTY:
      LOG_DBG("WS", "Zero-byte upload complete: %.*s", int(x.len), first);
      break;
    case XP_WEB_WS_COMPLETE:
      LOG_DBG("WS", "Upload complete: %.*s (%d bytes in %lu ms, %.1f KB/s)", int(x.len), first, a,
              static_cast<unsigned long>(b), kbps);
      break;
    case XP_WEB_WS_REMOVED:
      LOG_DBG(y.len == 3 ? "WEB" : "WS", "Deleted incomplete upload: %.*s", int(x.len), first);
      break;
    case XP_WEB_WS_REMOVE_FAILED:
      LOG_DBG(y.len == 3 ? "WEB" : "WS", "Failed to delete incomplete upload: %.*s", int(x.len), first);
      break;
  }
}
void xp_web_config_log(void*, uint32_t event, size_t count, XpWebText text) {
  const char* value = text.len ? reinterpret_cast<const char*>(text.data) : "";
  switch (static_cast<XpWebConfigDiagnostic>(event)) {
    case XP_WEB_CONFIG_PAGE:
      LOG_DBG("WEB", "Served settings page");
      break;
    case XP_WEB_CONFIG_SETTINGS:
      LOG_DBG("WEB", "Served settings API");
      break;
    case XP_WEB_CONFIG_SKIPPED:
      LOG_DBG("WEB", "Skipping oversized setting JSON for: %.*s", int(text.len), value);
      break;
    case XP_WEB_CONFIG_APPLIED:
      LOG_DBG("WEB", "Applied %d setting(s)", int(count));
      break;
    case XP_WEB_CONFIG_OPDS_LIST:
      LOG_DBG("WEB", "Served OPDS servers API (%zu servers)", count);
      break;
    case XP_WEB_CONFIG_OPDS_UPDATED:
      LOG_DBG("WEB", "Updated OPDS server at index %d", int(count));
      break;
    case XP_WEB_CONFIG_OPDS_ADDED:
      LOG_DBG("WEB", "Added new OPDS server: %.*s", int(text.len), value);
      break;
    case XP_WEB_CONFIG_OPDS_DELETED:
      LOG_DBG("WEB", "Deleted OPDS server at index %d", int(count));
      break;
    case XP_WEB_CONFIG_WIFI_LIST:
      LOG_DBG("WEB", "Served Wi-Fi credentials API (%zu network(s))", count);
      break;
    case XP_WEB_CONFIG_WIFI_UPDATED:
      LOG_DBG("WEB", "Updated Wi-Fi network at index %d (SSID: %.*s)", int(count), int(text.len), value);
      break;
    case XP_WEB_CONFIG_WIFI_ADDED:
      LOG_DBG("WEB", "Added Wi-Fi network: %.*s", int(text.len), value);
      break;
    case XP_WEB_CONFIG_WIFI_DELETED:
      LOG_DBG("WEB", "Deleted Wi-Fi network at index %d (SSID: %.*s)", int(count), int(text.len), value);
      break;
  }
}
void xp_web_plugin_log(void*, uint32_t event, XpWebText a, XpWebText b) {
  switch (static_cast<XpWebPluginDiagnostic>(event)) {
    case XP_WEB_PLUGIN_REJECTED:
      LOG_ERR("WEB", "Rejected plugin file write: plugin='%.*s' path='%.*s'", int(a.len),
              reinterpret_cast<const char*>(a.data), int(b.len), reinterpret_cast<const char*>(b.data));
      break;
    case XP_WEB_PLUGIN_SERVED:
      LOG_DBG("WEB", "Served plugin runner page");
      break;
    case XP_WEB_PLUGIN_JSON_OOM:
      LOG_ERR("WEB", "OOM: JSON response");
      break;
  }
}
void xp_web_fetch_log(void* ctx, uint32_t event, size_t bytes, uint32_t elapsed, const char* text, bool connected) {
  const auto& url = tls(ctx).url;
  switch (static_cast<XpWebFetchDiagnostic>(event)) {
    case XP_WEB_FETCH_PROGRESS:
      LOG_DBG("WEB", "Fetch %u bytes, heap %u", (unsigned)bytes, (unsigned)ESP.getFreeHeap());
      break;
    case XP_WEB_FETCH_FAILED:
      LOG_ERR("WEB", "Fetch failed after %u bytes in %lu ms: %s", (unsigned)bytes, (unsigned long)elapsed, url.c_str());
      break;
    case XP_WEB_FETCH_DONE:
      LOG_INF("WEB", "Fetch %s: %u bytes in %lu ms, browser %s: %s", text, (unsigned)bytes, (unsigned long)elapsed,
              connected ? "connected" : "disconnected", url.c_str());
      break;
  }
}
void xp_web_job_log(void*, uint32_t event, uint32_t id, XpWebText plugin, XpWebText action) {
  switch (static_cast<XpWebJobDiagnostic>(event)) {
    case XP_WEB_JOB_QUEUED:
      LOG_INF("WEB", "Plugin job %u queued: %.*s/%.*s", (unsigned)id, static_cast<int>(plugin.len),
              reinterpret_cast<const char*>(plugin.data), static_cast<int>(action.len),
              reinterpret_cast<const char*>(action.data));
      break;
    case XP_WEB_JOB_EXPIRED:
      LOG_INF("WEB", "Plugin job %u lease expired; requeued", (unsigned)id);
      break;
    case XP_WEB_JOB_STALE:
      LOG_INF("WEB", "Plugin job %u: stale completion ignored", (unsigned)id);
      break;
    case XP_WEB_JOB_DONE:
    case XP_WEB_JOB_FAILED:
      LOG_INF("WEB", "Plugin job %u %s", (unsigned)id, event == XP_WEB_JOB_DONE ? "done" : "failed");
      break;
  }
}
void xp_web_font_log(void*, uint32_t event, XpWebText a, XpWebText b, size_t bytes, bool valid) {
  const char* x = a.len ? reinterpret_cast<const char*>(a.data) : "";
  const char* y = b.len ? reinterpret_cast<const char*>(b.data) : "";
  switch (static_cast<XpWebFontDiagnostic>(event)) {
    case XP_WEB_FONT_SERVED:
      LOG_DBG("WEB", "Served fonts page");
      break;
    case XP_WEB_FONT_BAD_FAMILY:
      LOG_ERR("WEB", "Invalid font family name: %.*s", int(a.len), x);
      break;
    case XP_WEB_FONT_BAD_NAME:
      LOG_ERR("WEB", "Invalid font filename: %.*s", int(a.len), x);
      break;
    case XP_WEB_FONT_DIR_FAILED:
      LOG_ERR("WEB", "Failed to create font family dir");
      break;
    case XP_WEB_FONT_OOM:
      LOG_ERR("WEB", "OOM: font upload buffer");
      break;
    case XP_WEB_FONT_OPEN_FAILED:
      LOG_ERR("WEB", "Failed to open font file for write: %.*s", int(a.len), x);
      break;
    case XP_WEB_FONT_STARTED:
      LOG_DBG("WEB", "Font upload started: %.*s -> %.*s", int(a.len), x, int(b.len), y);
      break;
    case XP_WEB_FONT_BAD_MAGIC:
      LOG_ERR("WEB", "Invalid font magic bytes");
      break;
    case XP_WEB_FONT_WRITE_FAILED:
      LOG_ERR("WEB", "Font upload write failed: %.*s", int(a.len), x);
      break;
    case XP_WEB_FONT_ENDED:
      LOG_DBG("WEB", "Font upload end: valid=%d, %zu bytes", valid, bytes);
      break;
    case XP_WEB_FONT_ABORTED:
      LOG_DBG("WEB", "Font upload aborted");
      break;
    case XP_WEB_FONT_COMPLETE:
      LOG_DBG("WEB", "Font upload complete: %.*s", int(a.len), x);
      break;
    case XP_WEB_FONT_DELETED:
      LOG_DBG("WEB", "Deleted font family: %.*s", int(a.len), x);
      break;
    case XP_WEB_FONT_DELETE_FAILED:
      LOG_ERR("WEB", "Failed to delete font family: %.*s", int(a.len), x);
      break;
    case XP_WEB_FONT_JSON_OOM:
      LOG_ERR("WEB", "OOM: JSON response");
      break;
  }
}
void xp_web_crypto_oom(void*, const char* operation) { LOG_ERR("WEB", "OOM: crypto %s", operation); }
