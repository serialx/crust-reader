// The native owner of the screenshot border and of the redrawn screen, on its last revision, 9b3ebb9dc.
// ScreenshotBands.cpp and PopupPresentation.cpp held this text. p34 compares app/scene/shown.rs with it.
// showSaved is from loadSleepFrameBuffer in main.cpp on d1875a40a.
struct Feedback {
  GfxRenderer& renderer;
  int left, top, width, height;
  void draw() const { renderer.drawRect(left, top, width, height, 2, true); }

  PresentationRows* rows = nullptr;
  ResidentImageFrame* frame = nullptr;
  bool border = true;

  static bool paint(void* raw, const XpGlyphTarget& band, uint8_t) {
    auto& self = *static_cast<Feedback*>(raw);
    if (!self.rows->paintRows(band.buffer, band.originY, band.rows)) return false;
    if (self.border) {
      self.renderer.beginStripTarget(band.buffer, band.originY, band.rows);
      self.draw();
      self.renderer.endStripTarget();
    }
    return true;
  }
};

bool withFeedback(GfxRenderer& renderer, const PresentationSource* presentation, PresentationRows* rows, void* context,
                  void (*flash)(void*, void*)) {
  int top, right, bottom, left;
  renderer.getOrientedViewableTRBL(&top, &right, &bottom, &left);
  Feedback feedback{renderer, left + 1, top + 1, renderer.getScreenWidth() - left - right - 3,
                    renderer.getScreenHeight() - top - bottom - 3};
  feedback.rows = rows;
  ResidentImageFrame frame(renderer, Feedback::paint, &feedback);
  feedback.frame = &frame;
  if (!frame.prepare(display.isInverted()) || !frame.installPrepared(true)) return false;
  flash(context, &feedback);
  renderer.publishPresentation(presentation);
  LOG_INF("FBF", "Screenshot feedback bands=%u", frame.bands());
  return true;
}

void restore(void* raw) {
  auto& feedback = *static_cast<Feedback*>(raw);
  feedback.border = false;
  feedback.frame->repaintFirstBand();
  display.cleanupGrayscaleBuffers(nullptr);
}

bool restorePopupUnderlay(GfxRenderer& renderer, const PresentationSource* origin) {
  if (!origin) return false;
  struct Recovery {
    GfxRenderer& renderer;
    const PresentationSource* origin;
    bool restored = false;
  } recovery{renderer, origin};
  auto* owned = OwnedPresentation::from(origin);
  if (owned) owned->retain();
  origin->withPresentationRows(
      [](void* raw, PresentationRows& rows) {
        auto& recovery = *static_cast<Recovery*>(raw);
        auto& renderer = recovery.renderer;
        ResidentImageFrame frame(
            renderer,
            [](void* p, const XpGlyphTarget& band, uint8_t) {
              return static_cast<PresentationRows*>(p)->paintRows(band.buffer, band.originY, band.rows);
            },
            &rows);
        if (!frame.install(display.isInverted())) return;
        renderer.displayBuffer();
        renderer.publishPresentation(recovery.origin);
        recovery.restored = true;
      },
      &recovery);
  if (owned) owned->release();
  return recovery.restored;
}

bool showSaved(uint8_t* pixels) {
  ResidentImageFrame frame(
      renderer,
      [](void* raw, const XpGlyphTarget& strip, uint8_t) {
        memcpy(strip.buffer, static_cast<const uint8_t*>(raw) + strip.originY * strip.stride, strip.bufferLen);
        return true;
      },
      pixels);
  if (!frame.install()) return false;
  display.cleanupGrayscaleBuffers(pixels);
  renderer.publishPresentation(nullptr);
  return true;
}
