// One pass crosses the eight-label block boundary. Even an empty label owns a cursor slot.
namespace draw {
int cursor() {
  auto& r = renderer;
  r.setOrientation(GfxRenderer::Portrait);
  r.setClipRect(0, 0, 528, 792);
  const auto* fonts = r.getFontMap().raw();
  constexpr int32_t ids[] = {SMALL_FONT_ID, UI_10_FONT_ID, UI_12_FONT_ID};
  constexpr int primary = 154;
  static EpdFont face(&ubuntu_10_regular);
  r.insertFont(primary, EpdFontFamily(&face));
  assert(xp_sd_catalog_dirty(fonts, XP_SD_DISCOVER, false));
  auto replace = [&] {
    auto generation = fontTableGeneration.load();
    assert(xp_sd_bind_ui(fonts, "Guard", ids));
    assert(fontTableGeneration.load() != generation);
    r.setFallbackFont(primary, SMALL_FONT_ID);
    assert(r.isSdCardFont(SMALL_FONT_ID));
    assert(r.resolveTextFontId(primary, "한글", EpdFontFamily::REGULAR) == SMALL_FONT_ID);
    r.prewarmFallbackText(primary, "한글");
  };
  replace();
  auto labels = [&](int lines, int extra) {
    XpUiCommand c{};
    c.font = primary;
    c.rect = {14, 20, 61, 100};
    auto label = [&](const char* s) {
      r.drawUiText(c, {0, 0, 528, 792}, s);
      c.rect.y += 48;
    };
    label("");
    label("אבגד 7");
    label("हिन्दी");
    label("한글");
    r.drawTextRotated90CW(primary, 260, 230, "turn");
    label("next");
    label("");
    label("eighth");
    c.max_lines = lines;
    label("one two three four five");
    c.max_lines = 0;
    for (int i = 0; i < 1 + extra; ++i) label("");
  };
  panel.pixels.fill(0xff);
  labels(3, 0);
  const auto reference = panel.pixels;
  uint64_t hash = 14695981039346656037ULL;
  for (auto b : reference) hash = (hash ^ b) * 1099511628211ULL;
  assert(hash == 0x56d94c2296223db5ULL);
  panel.pixels.fill(0xff);
  labels(1, 0);
  assert(reference != panel.pixels);
  size_t requests;
  auto settled = [&] {
    assert(!PreparedScreenText::preparingOrReplaying(r));
    assert(!r.getFontCacheManager()->isScanning());
    assert(r.getFontMap().fallback(primary) == SMALL_FONT_ID);
    screenHeap::requireReleased();
  };
  {
    PreparedScreenText runs(r);
    runs.beginPreparation();
    labels(3, 0);
    assert(runs.finishPass());
    requests = screenHeap::preparationRequests();
    assert(requests > 2);
    for (int pass : {0, 1}) {
      if (pass) replace();
      panel.pixels.fill(0xff);
      sdGuard::forbidReads(true);
      assert(xp_font_screen_pin_resident(fonts));
      assert(runs.beginBand());
      labels(pass ? 1 : 3, 0);
      assert(runs.finishPass());
      sdGuard::forbidReads(false);
      assert(xp_font_screen_end(fonts));
      assert(panel.pixels == reference);
    }
  }
  settled();
  for (int delta : {-1, 1}) {
    {
      PreparedScreenText runs(r);
      runs.beginPreparation();
      labels(3, 0);
      assert(runs.finishPass() && xp_font_screen_pin_resident(fonts) && runs.beginBand());
      labels(3, delta);
      assert(!runs.finishPass() && !runs.beginBand());
      assert(xp_font_screen_end(fonts));
    }
    settled();
  }
  for (size_t n = 0; n < requests; ++n) {
    screenHeap::failAfter(n);
    {
      PreparedScreenText runs(r);
      runs.beginPreparation();
      labels(3, 0);
      assert(screenHeap::injected());
      assert(!runs.finishPass() && !runs.beginBand());
    }
    settled();
  }
  screenHeap::failAfter(SIZE_MAX);
  std::printf("Cursor, %zu preparation refusals\n", requests);
  return 0;
}
}  // namespace draw
