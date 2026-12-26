// 932e8e317 src/network/TransferRadio.cpp
void xp_web_activity_log(const char* message, uint32_t value) {
  LOG_DBG("WEBACT", "%s (%ld), free heap %u", message, static_cast<long>(value), ESP.getFreeHeap());
}
