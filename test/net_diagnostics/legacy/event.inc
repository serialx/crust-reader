// 932e8e317 src/util/PluginEventIo.cpp
void xp_event_denied(const char* path, bool manifest) {
  if (manifest) {
    LOG_ERR("PHTP", "Manifest file not allowed: %s", path);
  } else {
    LOG_ERR("PEVT", "unsafe download dest rejected: %s", path);
  }
}
void xp_event_restore_error(const char* path) { LOG_ERR("PEVT", "restore of %s failed", path); }
void xp_event_finished(const XpPluginSubscriber* sub, bool failed, bool stalled) {
  if (failed) {
    LOG_ERR("PEVT", "%s: outbox rewrite failed", sub->name);
  }
  LOG_DBG("PEVT", "%s: drained (stalled=%d)", sub->name, stalled);
}
