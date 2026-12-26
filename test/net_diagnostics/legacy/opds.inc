// 932e8e317 src/activities/browser/OpdsBrowserNative.cpp
void opds(uint32_t event, const char* a, const char* b, int32_t n) {
      switch (event) {
        case 5:
          LOG_ERR("OPDS", "LCP license fetch failed (status %d)", static_cast<int>(n));
          break;
        case 6:
          LOG_DBG("OPDS", "LCP fulfill: %s -> %s", a, b);
          break;
        case 7:
          LOG_ERR("OPDS", "LCP unlock failed (status %d)", static_cast<int>(n));
          break;
        case 12:
          LOG_ERR("LCPDEV", "Keygen failed");
          break;
        case 13:
          LOG_ERR("LCPDEV", "Enroll failed (status %d)", static_cast<int>(n));
          break;
        case 14:
          LOG_ERR("LCPDEV", "Cannot persist device identity");
          break;
        case 15:
          LOG_INF("LCPDEV", "Enrolled as %s", a);
          break;
        case 18:
          LOG_ERR("BKEY", "Wrap failed");
          break;
        default:
          break;
      }
}
extern "C" void xp_opds_truncated() { LOG_INF("OPDS", "Feed truncated to fit memory"); }
extern "C" void xp_opds_mkdir_failed(const char* folder) {
  LOG_ERR("OPDS", "mkdir failed for %s, using SD root", folder);
}
extern "C" void xp_opds_not_epub(uint32_t m) {
  LOG_ERR("OPDS", "Downloaded file is not an EPUB (magic %02x%02x%02x%02x)", static_cast<unsigned>(m >> 24),
          static_cast<unsigned>((m >> 16) & 0xff), static_cast<unsigned>((m >> 8) & 0xff),
          static_cast<unsigned>(m & 0xff));
}
extern "C" void xp_opds_downloading(const char* url, const char* path) {
  LOG_DBG("OPDS", "Downloading: %s -> %s", url, path);
}
extern "C" void xp_opds_move_failed(const char* path) { LOG_ERR("OPDS", "Failed to move download to %s", path); }
extern "C" void xp_opds_details_memory() { LOG_ERR("OPDS", "OOM: publication details"); }
extern "C" void xp_opds_cover_heap() { LOG_INF("OPDS", "Skipping cover: low heap"); }
extern "C" void xp_opds_cover_failed(int32_t code) {
  LOG_ERR("OPDS", "Cover download failed: %d", static_cast<int>(code));
}
extern "C" void xp_opds_tokens_failed(const char* url) { LOG_ERR("OPDS", "Failed to persist OPDS tokens for %s", url); }
extern "C" void xp_opds_cache_failed(const char* path) { LOG_ERR("BookCache", "Failed to clear cache: %s", path); }
extern "C" void xp_opds_cache_checked(const char* path) {
  LOG_DBG("BookCache", "Done checking metadata cache for: %s", path);
}
