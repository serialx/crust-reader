bool ViewerImagePresentation::showSleep(const bool invert) {
  const auto mode =
      BoardConfig::usesSsd1677BandPath() ? HalDisplay::GrayscaleMode::Absolute : HalDisplay::GrayscaleMode::Direct;
  const bool relative = gray && !absolute && BoardConfig::usesUltraChipX4BandPath() && !display.isInverted();
  if (!complete || (gray && !relative && !renderer.grayscaleCapabilities(mode).supported())) return false;
  invertPixels = invert;
  ResidentImageFrame frame(renderer, paint, this);
  // Non-Quick sleep has no frame-file writer after this update.
  if (gray && !relative) frame.setPass(1);
  if (!frame.install()) return false;
  if (gray) {
    if (relative) {
      renderer.displayGrayscaleBase(HalDisplay::HALF_REFRESH);
      frame.setPass(1);
    } else if (!renderer.displayGrayscaleBase(mode)) {
      return false;
    }
    renderer.copyGrayscaleLsbBuffers();
    frame.setPass(2);
    renderer.copyGrayscaleMsbBuffers();
    renderer.displayGrayBuffer();
  } else {
    renderer.displayBuffer(HalDisplay::HALF_REFRESH);
  }
  LOG_INF("SLP", "Sleep bitmap bands=%u gray=%u", frame.bands(), gray);
  return true;
}
bool SleepOverlayPixels::show(bool gray) {
  const auto mode =
      BoardConfig::usesSsd1677BandPath() ? HalDisplay::GrayscaleMode::Absolute : HalDisplay::GrayscaleMode::Direct;
  const bool supported = gray && renderer.grayscaleCapabilities(mode).supported();
  relative = gray && !supported && BoardConfig::usesUltraChipX4BandPath() && !display.isInverted();
  if (!ready || (gray && !supported && !relative) || (background && !background.prepare())) return false;
  ResidentImageFrame frame(renderer, paint, this);
  if (gray && !relative) frame.setPass(1);
  if (!frame.install()) {
    return false;
  }
  if (gray) {
    if (relative) {
      renderer.displayGrayscaleBase(HalDisplay::HALF_REFRESH);
      frame.setPass(1);
    } else if (!renderer.displayGrayscaleBase(mode)) {
      background.reset();
      return false;
    }
    renderer.copyGrayscaleLsbBuffers();
    frame.setPass(2);
    renderer.copyGrayscaleMsbBuffers();
    renderer.displayGrayBuffer();
  } else
    renderer.displayBuffer(HalDisplay::HALF_REFRESH);
  LOG_INF("SLP", "Transparent sleep bands=%u", frame.bands());
  return true;
}
