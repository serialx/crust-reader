// Frozen status_facts at fd624d61d.
[](XpEpubStatusFacts* out, uint8_t phase) {
  if (phase < XP_EPUB_STATUS_COMMIT) {
    captureStatusLayout(*target, out, BookmarkStatusIcon + 4);
  }
  if (phase == XP_EPUB_STATUS_PREPARE) return;
  auto sampleClock = [&] {
    out->clock_valid = out->clock_mode && out->clock_available &&
                       halClock.formatTime(reinterpret_cast<char*>(out->clock), sizeof(out->clock), out->clock_12h);
  };
  if (phase != XP_EPUB_STATUS_XTC_COMMIT) sampleClock();
  if (out->show_battery) {
    out->battery_percent = powerManager.getBatteryPercentage();
    out->charging = gpio.isUsbConnected();
  }
  if (phase == XP_EPUB_STATUS_XTC_COMMIT) sampleClock();
}
