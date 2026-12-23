#include "Fixture.h"
#include "methods.inc"

extern "C" bool h4_visit(const PresentationSource*, PresentationSource::Use, void*);
extern "C" void h4_take(DetachedRows* rows, void** owner, const DetachedRows::Operations** ops) {
  rows->take(*owner, *ops);
}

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

bool ListBandPresentation::prepare(XpPaintedList* list, int, bool) {
  auto* s = list->footer;
  if (!footer({}, {}, {s[0], s[1], s[2], s[3]})) return false;
  if (!statusPreview({}, {}, 40, list->preview)) return false;
  // A failed font pass can leave a pending capture. The adapter must not
  // install the plan or sample the sensors even when that pointer is set.
  events += 'S';
  return failure != Failure::Scan;
}

static bool replay(void* raw, PresentationSource::Use use, void* ctx, DetachedRows*, bool) {
  auto& sample = *static_cast<StatusPreviewSample*>(raw);
  ListBandPresentation frame{renderer};
  SleepListLeaf leaf{{reinterpret_cast<const char*>(&sample)}};
  if (!freezeStatusPreview(renderer, frame, {}, {}, leaf)) return false;
  assert(!frame.preview.capture && frame.preview.frozen == &sample);
  PresentationRows rows{&frame, [](void*, uint8_t*, int, int) -> bool { std::abort(); }};
  use(ctx, rows);
  return true;
}

static void observe(void*, PresentationRows& rows) {
  const auto& frame = *static_cast<ListBandPresentation*>(rows.owner);
  const auto& sample = *frame.preview.frozen;
  const auto& f = sample.facts;
  printf("saved %s %d %d %d %d %s %d %d\n", frame.preview.title, f.screen_height, f.battery_percent, f.charging,
         sample.layoutPercent, f.clock_valid ? reinterpret_cast<const char*>(f.clock) : "-", f.clock_available,
         frame.popupUnderlay == ListBandPresentation::PopupUnderlay::StatusDigits);
}

using Title = CrossPointSettings::STATUS_BAR_TITLE;
static void preview(bool physical, bool swapped, Title mode, Failure failure = Failure::None, bool hasClock = false) {
  printf("@preview %d %d %d %d %d\n", physical, swapped, mode, int(failure), hasClock);
  events.clear();
  available = hasClock;
  percent = 15;
  mappedInputManager.swapped = swapped;
  layout.title_mode = mode;
  layout.show_battery = mode != Title::HIDE_TITLE;
  layout.show_battery_percent = mode == Title::BOOK_TITLE;
  layout.clock_mode = mode != Title::CHAPTER_TITLE;
  layout.clock_12h = true;
  XpUiCommand command{};
  XpUiScene scene{&command, nullptr, nullptr, 1, 1};
  StatusPreviewSample sample{};
  XpPaintedList list{&command, nullptr, "Status", nullptr, {"Back", "OK", "Prev", "Next"}, 1};
  const char* captions[] = {"A", "B", "C", "D"};
  if (physical) list.remap_captions = captions;
  list.preview = &sample;
  ListBandPresentation frame{renderer};
  frame.failure = failure;
  const bool ok = RustActivityAdapter::preparePaintedList(frame, scene, list);
  printf("installed %d %d [%s]\n", ok, list.preview_installed, events.c_str());
  if (!ok) return;
  StatusPreviewSample saved = sample;
  sample = {};
  percent = 4;
  available = false;
  layout = {};
  events.clear();
  PresentationSource source{&saved, replay};
  assert(h4_visit(&source, observe, nullptr));
  printf("replay [%s]\n", events.c_str());
}

int main(int argc, char**) {
  // The parent trace has no theme rectangle, so this check runs alone.
  if (argc > 1) return rectangles(), 0;
  headers();
  titles();
  preview(false, false, Title::BOOK_TITLE);
  preview(false, true, Title::CHAPTER_TITLE);
  preview(true, true, Title::HIDE_TITLE);
  preview(true, true, Title::HIDE_TITLE, Failure::None, true);
  preview(false, true, Title::BOOK_TITLE, Failure::Caption);
  preview(false, true, Title::BOOK_TITLE, Failure::Scan);
  preview(false, true, Title::BOOK_TITLE, Failure::Install);
}
