// One pass crosses the eight-label block boundary. Even an empty label owns a cursor slot.
namespace draw {
int cursor() {
  auto& r = renderer;
  r.setOrientation(GfxRenderer::Portrait);
  r.setClipRect(0, 0, 528, 792);
  // A cold RTL label must reserve the bidi workspace before its line bytes.
  screenHeap::failAfter(1);
  {
    PreparedScreenText cold(r);
    cold.beginPreparation();
    r.drawText(UI_10_FONT_ID, 0, 0, "אב");
    assert(screenHeap::injected() && !cold.finishPass() && !cold.beginBand());
  }
  screenHeap::failAfter(SIZE_MAX);
  screenHeap::requireReleased();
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
  // Layout, seven runs and the second label block. The last wrapped run
  // releases before its block, then the inline labels release in reverse.
  size_t order[] = {9, 8, 7, 6, 5, 4, 3, 2, 1};
  assert(screenHeap::releasedInOrder(order, std::size(order)));
  std::swap(order[0], order[1]);
  assert(!screenHeap::releasedInOrder(order, std::size(order)));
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
  // The SDK metric stream is independent of the labels. Each stream crosses
  // its own block boundary. Swap unlike queries as a planted order fault.
  PreparedGfxTarget target(r, primary, primary, primary, primary);
  using Trace = std::array<int16_t, 10>;
  auto metrics = [&](int count, bool swapped) {
    Trace result{};
    for (int i = 0; i < count; ++i) {
      if (i == (swapped ? 7 : 8))
        result[i] = target.measureText(0, "eight", {}).width;
      else
        result[i] = target.lineHeight(0);
    }
    return result;
  };
  for (int test : {0, 1, 2, 3}) {
    {
      PreparedScreenText runs(r);
      runs.beginPreparation();
      auto trace = metrics(9, false);
      assert(trace[0] > 0 && trace[8] > 0);
      labels(3, 0);
      assert(runs.finishPass());
      assert(xp_font_screen_pin_resident(fonts) && runs.beginBand());
      labels(1, 0);
      const auto actual = metrics(test == 1 ? 8 : test == 2 ? 10 : 9, test == 3);
      assert(runs.finishPass() == (test == 0));
      if (!test) assert(trace == actual);
      assert(xp_font_screen_end(fonts));
    }
    settled();
  }
  {
    PreparedScreenText outer(r);
    outer.beginPreparation();
    r.drawText(primary, 0, 0, "first");
    {
      PreparedScreenText inner(r);
      assert(!PreparedScreenText::preparingOrReplaying(r));
      inner.beginPreparation();
      r.drawText(primary, 0, 0, "inside");
      assert(inner.finishPass());
    }
    assert(PreparedScreenText::preparingOrReplaying(r));
    r.drawText(primary, 0, 0, "last");
    assert(outer.finishPass() && outer.beginBand());
    assert(PreparedScreenText::replayNext(r) && PreparedScreenText::replayNext(r));
    assert(outer.finishPass());
  }
  settled();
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
