// The frame stays live across START and FINISH. xp-display owns any history.
uint8_t* pixels;
bool lent;
void invertPixels() {
  for (uint32_t i = 0; i < display.getBufferSize(); ++i) pixels[i] ^= 0xff;
}
void* panelAllocate(void*, uint32_t bytes, uint32_t caps) {
  if (caps == XP_DISPLAY_ALLOC_DEFAULT) return malloc(bytes);
  if (caps == XP_DISPLAY_ALLOC_PSRAM_ONLY || caps == XP_DISPLAY_ALLOC_PSRAM_THEN_INTERNAL) {
    auto* p = heap_caps_malloc(bytes, MALLOC_CAP_SPIRAM);
    if (p || caps == XP_DISPLAY_ALLOC_PSRAM_ONLY) return p;
  }
  if (caps == XP_DISPLAY_ALLOC_INTERNAL || caps == XP_DISPLAY_ALLOC_PSRAM_THEN_INTERNAL)
    return heap_caps_malloc(bytes, MALLOC_CAP_INTERNAL);
  return nullptr;
}
void beginBuffered() {
  static const XpDisplayPlatform platform{XP_DISPLAY_PLATFORM_VERSION, sizeof(XpDisplayPlatform), nullptr,
                                         panelAllocate, [](void*, void* p) { heap_caps_free(p); }};
  const XpDisplayInitOptions options{XP_DISPLAY_INIT_OPTIONS_VERSION, sizeof(XpDisplayInitOptions), 1, &platform};
  const auto& board = BoardConfig::ACTIVE;
  XpDisplayConfig config{XP_DISPLAY_ABI_VERSION, sizeof(XpDisplayConfig), XP_DISPLAY_SSD1677, 0,
                         board.displayWidth, board.displayHeight, 0, nullptr, 0};
  if (BoardConfig::isPaperMono()) config.controller = XP_DISPLAY_PAPER_MONO;
  if (BoardConfig::isEegoA4()) config.controller = XP_DISPLAY_UC8279C_A4;
  if (board.displayController == HalDisplay::Controller::UC8179) config.controller = XP_DISPLAY_UC8179;
  if (board.displayController == HalDisplay::Controller::UC8279) config.controller = XP_DISPLAY_UC8279_X4;
  if (config.controller == XP_DISPLAY_SSD1677) {
    if (board.orientation.mirrorX) config.flags |= XP_DISPLAY_SSD1677_MIRROR_X;
    if (board.orientation.mirrorY) config.flags |= XP_DISPLAY_SSD1677_MIRROR_Y;
    if (BoardConfig::isOnePage()) config.variant = XP_DISPLAY_SSD1677_ONEPAGE;
    if (BoardConfig::isWsEpaper397()) config.variant = XP_DISPLAY_SSD1677_WS397;
    if (BoardConfig::isSticky() || BoardConfig::isPicco()) config.variant = XP_DISPLAY_SSD1677_STICKY;
    if (BoardConfig::isMetalioEInk4()) config.variant = XP_DISPLAY_SSD1677_METALIO;
  } else {
    config.variant = board.displayControllerVariant;
  }
  pixels = static_cast<uint8_t*>(panelAllocate(nullptr, display.getBufferSize(), XP_DISPLAY_ALLOC_PSRAM_THEN_INTERNAL));
  if (!pixels || xp_display_init_v2(state, sizeof(state), &config, &options) != XP_DISPLAY_OK) abort();
  display.clearScreen();
}
