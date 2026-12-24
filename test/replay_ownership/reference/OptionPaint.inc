// The native painter of a live option popup, on its last revision, 9edf4bd46. OptionPopup.h held this text.
// h7 and p33 compare app/epub/option_popup with it. The widget fixtures of reader_lifecycle draw with it.
  void paintFrozenDialog(GfxRenderer& renderer, int selection) const { paintDialog<true>(renderer, selection); }

  void render(const GfxRenderer& renderer) const {
    if (active.load()) paintDialog<false>(renderer, 0);
  }

  template <bool frozen>
  void paintDialog(const GfxRenderer& renderer, int selection) const {
    paintContent<frozen>(renderer, selection, *this, interactions, this);
  }

  template <bool frozen, class Content, size_t capacity>
  static void paintContent(const GfxRenderer& renderer, int selection, const Content& content,
                           freeink::ui::InteractionBuffer<capacity>& interactions, const OptionPopup* live) {
    namespace fui = freeink::ui;

    // Per-render target: a GfxRendererTarget is a renderer reference plus
    // three font ids, so rebuilding it here is trivially cheap and always
    // tracks the live orientation and uiScale fonts; a target held across
    // show() would stale-bind both after a rotation or scale change.
    fui::GfxRendererTarget target = makeUiTarget(renderer);
    const fui::ThemeTokens& theme = refreshSharedUiThemeTokens(target);
    // Frame stores a const DeviceContext&; keep it in a local that outlives
    // the frame (a deviceContext() temporary would dangle).
    const fui::DeviceContext device = target.deviceContext();
    // Routing happens on the loop task against the member buffer; the frame
    // itself never dispatches, so it gets an empty snapshot.
    const fui::InputSnapshot noInput{};

    // Builds into the generation handleInput()'s routePublished()/
    // publishedData() aren't currently reading, so the loop task never sees
    // this table mid-rebuild — see publish() below and
    // InteractionBuffer::beginPublishCycle().
    interactions.beginPublishCycle();
#if FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3
    RecordingUiTarget recordingTarget(target, renderer);
    fui::Frame<capacity> frame(frozen && renderer.recordingPlan() ? static_cast<fui::DrawTarget&>(recordingTarget)
                                                                  : static_cast<fui::DrawTarget&>(target),
                               device, noInput, interactions);
#else
    fui::Frame<capacity> frame(target, device, noInput, interactions);
#endif

    const auto& metrics = UITheme::getInstance().getMetrics();
    const int count = static_cast<int>(content.optionCount());
    if (!count) return;

    option_dialog::Dialog dialog;
    dialog.title = content.caption();
    dialog.headline = content.subject();
    dialog.message = content.body();
    dialog.font = fui::GfxRendererTarget::FONT_BODY;
    const int16_t innerPadding = static_cast<int16_t>(metrics.optionPopupInnerPadding);
    dialog.padding = fui::Insets{innerPadding, innerPadding, innerPadding, innerPadding};
    dialog.gap = static_cast<int16_t>(metrics.optionPopupItemSpacing);
    dialog.pill = theme.listSelectionStyle == fui::SelectionStyle::InvertFill && theme.listRowRadius > 0;
    dialog.pillRadius = theme.listRowRadius;
    dialog.borderWidth = static_cast<uint8_t>(metrics.popupFrameThickness);
    dialog.radius = static_cast<uint8_t>(metrics.popupCornerRadius);
    dialog.buttonHeight =
        fui::clampI16(target.lineHeight(fui::GfxRendererTarget::FONT_BODY) + metrics.optionPopupSelectionVPadding * 2);

    // Fixed fraction of the screen, clamped by the theme's side margins; the
    // old max-text-width sizing is gone, long labels wrap inside the buttons.
    const auto safe = UITheme::getInstance().getScreenSafeArea(renderer, true, false);
    const fui::Rect screen{fui::clampI16(safe.x), fui::clampI16(safe.y), fui::clampI16(safe.width),
                           fui::clampI16(safe.height)};
    const int16_t width =
        fui::clampI16(std::min<int>(screen.width * 3 / 4, screen.width - metrics.optionPopupDialogSideMargin * 2));
    // One gap precedes each button, including the first.
    const int captionHeight = option_dialog::height(target, dialog, width, 0);
    const int maxHeight = screen.height - metrics.optionPopupDialogSideMargin * 2;
    const int visibleCount =
        std::clamp((maxHeight - captionHeight) / (dialog.buttonHeight + dialog.gap), 1, std::min(count, MAX_OPTIONS));
    const int selected = !frozen && live ? live->selectedIndex.load() : selection;
    int firstOption = content.firstOption;
    if (live && (!frozen || selected == live->selectedIndex.load())) {
      firstOption = live->updateWindow(selected, visibleCount, count);
    }
    const int16_t height = option_dialog::height(target, dialog, width, visibleCount);
    const fui::Rect dialogRect = fui::centeredRect(screen, fui::Size{width, height});

    // Chrome guard first, options after: route() scans newest-first, so the
    // option buttons win inside the dialog and the guard absorbs the rest.
    frame.hit(dialogRect, ACTION_CHROME, 0, fui::InputTouch);
    // Touch only: physical buttons stay on the legacy wrap/confirm path above,
    // so the buffer never competes with it for focus/confirm dispatch.
    option_dialog::paint(frame, dialogRect, dialog, firstOption, visibleCount, selected, ACTION_OPTION,
                         [&](int index) { return content.optionLabel(index); });
    if (visibleCount < count) {
      constexpr int16_t barWidth = 4;
      const int trackHeight = visibleCount * (dialog.buttonHeight + dialog.gap) - dialog.gap;
      const int trackY = dialogRect.bottom() - dialog.padding.bottom - trackHeight;
      const int16_t barX = fui::clampI16(dialogRect.right() - dialog.padding.right / 2 - barWidth / 2);
      const int thumbHeight = std::max<int>(barWidth, trackHeight * visibleCount / count);
      const int thumbY = trackY + (trackHeight - thumbHeight) * firstOption / (count - visibleCount);
      frame.target().fill({barX, fui::clampI16(trackY), barWidth, fui::clampI16(trackHeight)},
                          fui::Paint::dither(fui::Color::LightGray));
      frame.target().fill({barX, fui::clampI16(thumbY), barWidth, fui::clampI16(thumbHeight)},
                          fui::Paint::solid(fui::Color::Black));
    }
    // Atomically make this generation the one handleInput() reads, now that
    // every hit() call for this frame is done.
    if constexpr (!frozen) {
      interactions.publish();
      live->uiReady = true;
    }
  }
