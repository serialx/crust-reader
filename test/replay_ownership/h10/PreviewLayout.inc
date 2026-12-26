// Frozen X3 preview placement from f797cbef2. The sensor sample still comes from production.
extern "C" void xp_native_preview_layout(StatusPreviewSample* sample) {
  constexpr int captionPadding = 40;
  const int hints = UITheme::getInstance().getMetrics().buttonHintsHeight;
  sample->captionX = (renderer.getScreenWidth() - renderer.getTextWidth(UI_10_FONT_ID, tr(STR_PREVIEW))) / 2;
  sample->captionY = renderer.getScreenHeight() - UITheme::getInstance().getStatusBarHeight() - hints - captionPadding;
  captureStatusLayout(renderer, &sample->facts, nullptr);
  sample->facts.screen_height -= hints;
}
