// 932e8e317 src/activities/network/NetworkModeAssets.cpp
extern "C" void xp_mode_scroll(int32_t delta, uint16_t count) {
  LOG_DBG("LIST", "%s swipe delta=%d count=%d", "NetworkModeSelection", static_cast<int>(delta), count);
}

extern "C" void xp_mode_scene_error(bool invalid) {
  if (invalid)
    LOG_ERR("RUI", "Invalid scene in %s", "NetworkModeSelection");
  else
    LOG_ERR("RUI", "Cannot build scene in %s", "NetworkModeSelection");
}
