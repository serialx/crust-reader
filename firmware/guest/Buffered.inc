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
#if FREEINK_DEVICE_X4PRO || FREEINK_DEVICE_X4CLASSIC || FREEINK_DEVICE_PICCO || FREEINK_DEVICE_STICKY
extern "C" uint16_t board_display_id();
#endif
bool packedPanel;
bool identifyPanel() {
#if FREEINK_DEVICE_X4PRO || FREEINK_DEVICE_X4CLASSIC || FREEINK_DEVICE_PICCO || FREEINK_DEVICE_STICKY
  const auto id = board_display_id();
  auto& board = BoardConfig::ACTIVE;
  board.displayControllerVariant = static_cast<uint8_t>(id);
  switch (id >> 8) {
    case 1: packedPanel = true; break;
    case 2: board.displayController = HalDisplay::Controller::UC8179; return true;
    case 3: board.displayController = HalDisplay::Controller::UC8279; return true;
  }
#endif
  return false;
}
void beginBuffered() {
  identifyPanel();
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
  if (packedPanel) config.controller = XP_DISPLAY_SSD2677;
  if (config.controller == XP_DISPLAY_SSD1677) {
    if (board.orientation.mirrorX) config.flags |= XP_DISPLAY_SSD1677_MIRROR_X;
    if (board.orientation.mirrorY) config.flags |= XP_DISPLAY_SSD1677_MIRROR_Y;
    if (BoardConfig::isOnePage()) config.variant = XP_DISPLAY_SSD1677_ONEPAGE;
    if (BoardConfig::isWsEpaper397()) config.variant = XP_DISPLAY_SSD1677_WS397;
    if (BoardConfig::isSticky() || BoardConfig::isPicco()) config.variant = XP_DISPLAY_SSD1677_STICKY;
    if (BoardConfig::isMetalioEInk4()) config.variant = XP_DISPLAY_SSD1677_METALIO;
    if (BoardConfig::isPicco()) {
      switch (board.displayControllerVariant) {
        case 1: config.variant = XP_DISPLAY_SSD1677_PICCO_YRD; break;
        case 2: config.variant = XP_DISPLAY_SSD1677_PICCO_DEPG; break;
        case 3: config.variant = XP_DISPLAY_SSD1677_PICCO_OPM; break;
      }
    }
  } else if (config.controller == XP_DISPLAY_UC8179 || config.controller == XP_DISPLAY_UC8279_X4) {
    // RustPanelDriver.cpp:94-96,135-211. These records outlive the driver.
    static constexpr XpDisplayUltraChipConfig uc8179{
        0x3f, 0x0a, 0x20, 0, {0x25, 0x25, 0x3c, 0x25}, 2, 2, 0x1e, 0x5a, 0x29, 0xa9, 0x29, 0x22,
        600, 0, 1, 0, 1, 0};
    static constexpr XpDisplayUltraChipConfig uc8279{
        0x37, 0x4d, 0x20, 0x0e, {}, 2, 2, 0x1e, 0x5a, 0x97, 0x97, 0xd7, 0,
        600, 120, 0, FREEINK_DEVICE_X4CLASSIC, 0, 0};
    config.controller_config = config.controller == XP_DISPLAY_UC8179 ? &uc8179 : &uc8279;
    config.controller_config_size = sizeof(uc8279);
    config.variant = board.displayControllerVariant;
  }
#if FREEINK_DEVICE_PAPERMONO || FREEINK_DEVICE_PICCO || FREEINK_DEVICE_STICKY
  // PaperMonoDriver.cpp:11-25 and SsdRustPanel.h:270-276.
  if (BoardConfig::isPaperMono() || packedPanel) {
    static uint8_t scratch[FREEINK_DEVICE_PAPERMONO ? 16384 : 1024];
    static const XpDisplayRetainedConfig retained{scratch, sizeof(scratch), 0};
    config.controller_config = &retained;
    config.controller_config_size = sizeof(retained);
    config.variant = packedPanel ? BoardConfig::isSticky() : board.orientation.mirrorX && board.orientation.mirrorY;
  }
#endif
  pixels = static_cast<uint8_t*>(panelAllocate(nullptr, display.getBufferSize(), XP_DISPLAY_ALLOC_PSRAM_THEN_INTERNAL));
  if (!pixels || xp_display_init_v2(state, sizeof(state), &config, &options) != XP_DISPLAY_OK) abort();
#if FREEINK_DEVICE_X4PRO || FREEINK_DEVICE_X4CLASSIC
  // RustPanelDriver.cpp:905-909. The composer is the product's plane
  // transform and LUT data. xp-display still owns the panel state.
  if (config.controller == XP_DISPLAY_UC8179 || config.controller == XP_DISPLAY_UC8279_X4) {
    const auto* text = config.controller == XP_DISPLAY_UC8179 ? &freeink::ultrachip::composer<true>()
                                                              : &freeink::ultrachip::composer<false>();
    xp_display_extra(state, 1, &text, sizeof(text), 1);
  }
#endif
  display.clearScreen();
}

#if FREEINK_DEVICE_X4PRO || FREEINK_DEVICE_X4CLASSIC || FREEINK_DEVICE_EEGO_A4
extern "C" uint32_t board_vcom(uint32_t op, uint32_t readings);
bool usesHistory() {
  return BoardConfig::isEegoA4() || display.getController() == HalDisplay::Controller::UC8179 ||
         display.getController() == HalDisplay::Controller::UC8279;
}
#endif
