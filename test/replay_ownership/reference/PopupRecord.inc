// The native recorder of popups on its last revision, d1875a40a, as a free function.
// ListBandPresentation::recordPopups held this text. The harnesses use it for xp_popup_record, which is now in
// app/scene/overlay.rs, so their traces of the native list stay the traces of before. Each harness has the
// two functions declared here.
static void popupHeaderMetrics();
static GfxRenderer& popupRenderer(const RustRecording&);
static XpUiPlan* recordPopups(GfxRenderer& renderer, const ListBandPresentation::Popup* popups, unsigned length, size_t budget,
                              decltype(ListBandPresentation::fontGeneration)& fontGeneration,
                              ListBandPresentation::PopupUnderlay popupUnderlay, bool listPlan) {
  using Popup = ListBandPresentation::Popup;
  using PopupUnderlay = ListBandPresentation::PopupUnderlay;
  const auto* fonts = renderer.getFontMap().raw();
  auto paint = [&](XpUiPlan& plan) {
    GfxRenderer::RecordScope record(renderer, plan);
    for (unsigned i = 0; i < length; ++i) {
      const auto& popup = popups[i];
      switch (popup.kind) {
        case Popup::Kind::Message: {
          const auto bounds = BaseTheme::popupBounds(renderer, popup.message);
          BaseTheme::paintPopup(renderer, popup.message, bounds);
          if (popup.value != INT16_MIN) BaseTheme::paintPopupProgress(renderer, bounds, popup.value);
          break;
        }
        case Popup::Kind::Progress:
          BaseTheme::paintPopupProgress(renderer, *popup.progressBounds, popup.value);
          break;
        case Popup::Kind::Options:
          popup.options->paintFrozen(renderer, popup.value);
          break;
        default:
          std::abort();  // app/epub/option_popup/saved.rs paints a copied dialog.
      }
    }
  };
  ListBandPresentation::OwnedPlan plan(xp_ui_plan_create(residentpanel::width(), residentpanel::height(), budget));
  // A custom UI face can need new glyphs even when the popup uses its primary font.
  if (renderer.isSdCardFont(UI_12_FONT_ID)) {
    UiPlanMetrics metrics(fonts);
    if (!plan || !metrics.active()) return nullptr;
    if (listPlan) popupHeaderMetrics();
    const auto scanned = fontTableGeneration.load(std::memory_order_acquire);
    paint(*plan);
    const bool stable = scanned == fontGeneration && scanned == fontTableGeneration.load(std::memory_order_acquire);
    const bool keepList =
        popupUnderlay == PopupUnderlay::Bookmarks ||
        (popupUnderlay == PopupUnderlay::Settings && length == 1 && popups[0].kind == Popup::Kind::Options);
    const auto mode = keepList ? XP_PIXELS_OVER_LIST : XP_PIXELS_KERNING;
    const auto admission = xp_font_screen_load_pixels(fonts, mode, stable ? plan.get() : nullptr);
    if (admission != XP_FONT_SCREEN_BOUND && admission != XP_FONT_SCREEN_DEGRADED) return nullptr;
    if (admission == XP_FONT_SCREEN_DEGRADED)
      LOG_ERR("FBF", "Popup used built-in glyphs for unavailable SD characters");
    fontGeneration = fontTableGeneration.load(std::memory_order_acquire);
    if (!xp_ui_plan_ready(plan.get())) return nullptr;
    return plan.release();
  }
  if (!plan || !xp_font_screen_pin_resident(fonts)) return nullptr;
  const auto generation = fontTableGeneration.load(std::memory_order_acquire);
  paint(*plan);
  if (!xp_font_screen_end(fonts) || generation != fontTableGeneration.load(std::memory_order_acquire) ||
      !xp_ui_plan_ready(plan.get()))
    return nullptr;
  return plan.release();
}
extern "C" XpUiPlan* xp_popup_record(const RustRecording* request) {
  return recordPopups(popupRenderer(*request), request->entry, 1, request->budget, *request->generation, request->underlay, request->list);
}
