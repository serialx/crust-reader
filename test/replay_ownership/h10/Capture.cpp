#include "Fixture.h"
#include "methods.inc"

static void headers() {
  for (int kind = 0; kind < 4; ++kind) {
    printf("@style %d\n", kind);
    GUI.kind = kind;
    available = true;
    percent = 21;
    events.clear();
    ListBandPresentation frame{renderer};
    assert(frame.screenHeader({}, {}, nullptr, nullptr, false));
    printf("untitled [%s]\n", events.c_str());
    percent = 73;
    assert(frame.screenHeader({}, {}, "", nullptr, false));
    percent = 90;
    assert(frame.screenHeader({}, {}, "Retry", nullptr, false));
    printf("read [%s]\n", events.c_str());
  }
  printf("@frozen\n");
  events.clear();
  HeaderSample saved{35, false, "10:01"}, frozen{86, true, "10:02"};
  ListBandPresentation replay{renderer};
  replay.saved = &saved;
  assert(replay.screenHeader({}, {}, "Saved", nullptr, true));
  assert(replay.screenHeader({}, {}, "Explicit", nullptr, true, nullptr, &frozen));
  PreparedHeader first, second;
  first.capture(renderer, {}, "Original", nullptr, false, &saved);
  saved.clock[0] = '2';
  second.capture(renderer, {}, "Overwrite", nullptr, false, &frozen);
  first.paint(renderer, nullptr);
  printf("read [%s]\n", events.c_str());
}

// A theme header ignores the rectangle of its command.
static void rectangles() {
  XpUiCommand command{};
  command.rect = {1, 2, 3, 4};
  ListBandPresentation frame{renderer};
  const auto used = [&](bool theme) {
    assert(frame.screenHeader(command, {}, "Rect", nullptr, true, nullptr, nullptr, theme));
    const Rect& r = BaseTheme::headerBand;
    return std::array{r.x, r.y, r.width, r.height};
  };
  assert((used(false) == std::array{1, 2, 3, 4}));
  assert((used(true) == std::array{5, 6, 70, 8}));
}

static void titles() {
  printf("@title\n");
  XpUiCommand cut{};
  const char* title = "한글Title";
  HomeHeaderTarget target(renderer, title, &cut);
  fui::TextStyle style{};
  auto fit = [&](int width, const char* line) {
    events.clear();
    measured = line;
    target.text({width}, title, style);
    printf("%s %u [%s]\n", painted.c_str(), unsigned(cut.text_len), events.c_str());
    cut.generation = fontTableGeneration.load();
  };
  fit(80, "한글…");
  fit(80, "wrong");
  fit(44, "한…");
  ++fontTableGeneration;
  fit(44, "한글…");
  ++fonts.titleFontId;
  fit(44, "한…");
  style.bold = false;
  fit(44, "한글T…");
  fit(45, "other…");
  fit(45, title);
}

using Title = CrossPointSettings::STATUS_BAR_TITLE;
static void preview(bool physical, bool swapped, Title mode, bool hasClock = false) {
  printf("@preview %d %d %d 0 %d\n", physical, swapped, mode, hasClock);
  available = hasClock;
  percent = 15;
  mappedInputManager.swapped = swapped;
  layout.title_mode = mode;
  layout.show_battery = mode != Title::HIDE_TITLE;
  layout.show_battery_percent = mode == Title::BOOK_TITLE;
  layout.clock_mode = mode != Title::CHAPTER_TITLE;
  layout.clock_12h = true;
  const char* hints[] = {"Back", "OK", "Prev", "Next"};
  if (!physical) xp_native_list_map_labels(hints);
  GUI.drawButtonHints(renderer, hints[0], hints[1], hints[2], hints[3]);
  StatusPreviewSample sample{};
  xp_native_preview_layout(&sample);
  printf("caption %s %d %d\n", tr(STR_PREVIEW), sample.captionX, sample.captionY);
  // The layout reads no sensor. They change while the plan is installed.
  percent = 73;
  available = true;
  events.clear();
  xp_native_preview_sample(&sample);
  const auto& f = sample.facts;
  printf("saved %d %d %d %d %s %d %d\n", f.screen_height, f.battery_percent, f.charging, sample.layoutPercent,
         f.clock_valid ? reinterpret_cast<const char*>(f.clock) : "-", f.clock_available,
         f.show_battery_percent || (f.clock_available && f.clock_mode));
  printf("sampled [%s]\n", events.c_str());
}

int main(int argc, char**) {
  // The parent trace has no theme rectangle, so this check runs alone.
  if (argc > 1) return rectangles(), 0;
  headers();
  titles();
  preview(false, false, Title::BOOK_TITLE);
  preview(false, true, Title::CHAPTER_TITLE);
  preview(true, true, Title::HIDE_TITLE);
  preview(true, true, Title::HIDE_TITLE, true);
}
