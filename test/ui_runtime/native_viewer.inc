// Native rejection oracle at 790bd9e3f937cb4c70d8e3d82361d6ec294c4eeb.
XpUiInterest BmpViewerActivity::rustInterest(uint32_t now) const { return xp_ui_boot_interest(now, longPress); }
XpUiEffect BmpViewerActivity::updateRust(const XpUiInput& input) {
#if FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3
  if (auto* shown = displayedImage()) {
    XpUiImageRetry retry{shown->retry, shown->retryCurrent, shown->retryCover, committedImage};
    const auto effect = xp_ui_image_update(&state, &input, longPress, &retry);
    shown->retryCurrent = retry.current;
    return effect;
  }
#endif
  return xp_ui_image_update(&state, &input, longPress, nullptr);
}
  void render(RenderLock&&) override {
    if (!rustSceneRejected()) return;
#if FREEINK_UC8253_RESIDENT_ONLY
    if (retryPendingDiagnostic()) return;
#endif
    paintImageView();
  }

// Buffered multi-pass publication before the viewer moved to Rust.
  // Image/gray views publish together; a later successful hint cannot hide failure.
  class ViewPublication {
    BootUiActivity& owner;

   public:
    explicit ViewPublication(BootUiActivity& owner) : owner(owner) {
      owner.deferPublication = true;
      owner.viewsValid = true;
    }
    ~ViewPublication() {
      owner.deferPublication = false;
      if (owner.viewsValid) owner.publishRustScene(XpUiScene{});
    }
  };
bool BootUiActivity::paintBootViewInto(const XpUiBootView view, const XpUiRefresh refresh, const ViewData& data,
                                       const uint16_t flags, const XpUiBuffer& buffer) {
  const auto& m = UITheme::getInstance().getMetrics();
  XpUiBootLayout layout{};
  layout.screen = {0, 0, static_cast<int16_t>(renderer.getScreenWidth()),
                   static_cast<int16_t>(renderer.getScreenHeight())};
  layout.title_font = UI_10_FONT_ID;
  layout.small_font = SMALL_FONT_ID;
  layout.error_font = UI_12_FONT_ID;
  layout.side_padding = m.contentSidePadding;
  layout.top_padding = m.topPadding;
  layout.header_height = m.headerHeight;
  layout.spacing = m.verticalSpacing;
  layout.line_height = renderer.getLineHeight(UI_10_FONT_ID);
  layout.flags = flags;
  layout.view = view;
  layout.refresh = refresh;
  XpUiScene scene{};
  activeView = &data;
  const XpUiBootMetrics metrics{
      this, [](void* p, uint32_t h, int32_t f, uint8_t s) {
        const auto& self = *static_cast<BootUiActivity*>(p);
        const char* text = self.resourceText(h);
        return static_cast<int32_t>(text ? self.renderer.getTextWidth(f, text, static_cast<EpdFontFamily::Style>(s))
                                         : -1);
      }};
  bool result = xp_ui_boot_view(&layout, &metrics, &buffer, &scene);
  if (result && view == XP_UI_BOOT_MOON && scene.command_count == 1) positionMoon(renderer, buffer.commands[0].rect);
  if (result) {
    {
        result = paintRustScene(scene, !deferPublication);
    }
  }
  activeView = nullptr;
  if (!result) {
    viewsValid = false;
    rejectRustScene();
    LOG_ERR("RUI", "Cannot build boot/image scene");
  }
  return result;
}
