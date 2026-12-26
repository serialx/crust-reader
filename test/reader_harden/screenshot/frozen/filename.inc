void ScreenshotUtil::buildFilename(const XpAppScreenshot& info, char* buf, size_t bufSize) {
  const unsigned long ts = millis();
  const auto readerType = static_cast<ScreenshotInfo::ReaderType>(info.reader_type);

  // Rust has sanitized and terminated the snapshot before lending it.
  const char* sanitizedTitle = info.title;
  if (readerType == ScreenshotInfo::ReaderType::None || !*sanitizedTitle) {
    snprintf(buf, bufSize, "/screenshots/screenshot-%lu.bmp", ts);
    return;
  }

  int pct = info.progress_percent;
  if (pct < 0) pct = 0;
  if (pct > 100) pct = 100;

  // Two 63-byte components, fixed text and four decimal fields fit in 256 bytes.
  const int chapterNum = info.spine + 1;

  if (readerType == ScreenshotInfo::ReaderType::Epub && info.spine >= 0) {
    snprintf(buf, bufSize, "/screenshots/%s/%s_ch%d_p%d_%dpct_%lu.bmp", sanitizedTitle, sanitizedTitle, chapterNum,
             info.current_page, pct, ts);
  } else {
    snprintf(buf, bufSize, "/screenshots/%s/%s_p%d_%dpct_%lu.bmp", sanitizedTitle, sanitizedTitle, info.current_page,
             pct, ts);
  }
}
