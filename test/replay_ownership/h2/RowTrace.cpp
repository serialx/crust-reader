#include <vector>

#include "fixture.inc"

static GfxRenderer renderer;
static constexpr char FIRST[] = "first", SECOND[] = "second";
static bool esp_ptr_in_drom(const void* p) { return p == FIRST || p == SECOND; }

struct Display {
  bool isInverted() const { return false; }
  bool setResidentTextSource(Frame::Source* source, bool = false) {
    events += source ? " install" : " detach";
    if (!source) return true;
    static_cast<Frame*>(source->owner)->completedRows = transferredRows;
    return installOk;
  }
} display;

#include "native.inc"

static void flush(const char* phase) {
  std::cout << phase << events << std::endl;
  events.clear();
}

// Use different, order-sensitive byte transforms for the two popup plans.
// Record the exact drawing calls once per distinct plan, even on repeated reads.
bool xp_ui_plan_replay(const XpUiPlan* plan, const XpGlyphTarget* target) {
  static std::vector<std::string> plans;
  const auto calls = plan->calls.str();
  const size_t id = std::find(plans.begin(), plans.end(), calls) - plans.begin();
  if (id == plans.size()) {
    plans.push_back(calls);
    std::cout << "plan " << id << calls << '\n';
  }
  events += " layer" + std::to_string(id);
  const bool first = calls.find(" first ") != std::string::npos;
  assert(first || calls.find(" second ") != std::string::npos);
  for (size_t i = 0; i < target->bufferLen; ++i) {
    auto& byte = target->buffer[i];
    byte = first ? byte ^ 0x5a : byte + 7;
  }
  return true;
}

// The activity goes away at capture. Only this independent backing page
// survives. Keep the probe itself alive so an early release is deterministic.
struct Page {
  enum class State { Released, Captured, Prepared };
  State state = State::Released;
  uint8_t strip[residentpanel::bandRows * residentpanel::maxStride]{};

  static bool paint(void*, uint8_t* dest, int first, int count) {
    events += " page(" + std::to_string(first) + "," + std::to_string(count) + ")";
    for (int i = 0; i < count * residentpanel::stride(); ++i)
      dest[i] = static_cast<uint8_t>(first * residentpanel::stride() + i);
    return true;
  }
  static const uint8_t* read(void* p, int first, int count) {
    auto& page = *static_cast<Page*>(p);
    assert(page.state == State::Prepared);
    assert(first >= 0 && count > 0 && count <= 80 && first <= residentpanel::height() - count);
    paint(p, page.strip, first, count);
    return page.strip;
  }
  static void release(void* p) {
    auto& page = *static_cast<Page*>(p);
    assert(page.state != State::Released);
    events += " free";
    page.state = State::Released;
  }
  static bool prepare(void* p) {
    auto& page = *static_cast<Page*>(p);
    assert(page.state == State::Captured);
    events += " prepare";
    page.state = State::Prepared;
    return true;
  }
  static void discard(void* p) {
    auto& page = *static_cast<Page*>(p);
    assert(page.state == State::Prepared);
    events += " discard";
    page.state = State::Captured;
  }
} page;

struct Activity {
  ReaderActionLabels labels{{FIRST, SECOND}, {70, 40}};
  bool accept = true;
  static bool remember(void* p, const ReaderActionLabels& next) {
    auto& activity = *static_cast<Activity*>(p);
    events += " remember";
    if (!activity.accept) return false;
    activity.labels = next;
    return true;
  }
  static bool bare(void*, PresentationSource::Use use, void* context, DetachedRows* out, bool repeat) {
    if (!out) {
      PresentationRows rows{nullptr, Page::paint};
      use(context, rows);
      return true;
    }
    assert(repeat && page.state == Page::State::Released);
    events += " capture";
    page.state = Page::State::Captured;
    static constexpr DetachedRows::Operations ops{Page::read, Page::release, Page::prepare, Page::discard};
    out->adopt(&page, ops);
    return true;
  }
  static bool replay(void* p, PresentationSource::Use use, void* context, DetachedRows* out, bool repeat) {
    return ReaderActionPresentation::replay(renderer, {p, replay}, bare, static_cast<Activity*>(p)->labels, remember,
                                            use, context, out, repeat);
  }
  PresentationSource source{this, replay};
};
static std::unique_ptr<Activity> activity;

extern "C" void begin_activity() {
  assert(!activity && page.state == Page::State::Released);
  activity = std::make_unique<Activity>();
  renderer.displayed = &activity->source;
  renderer.measured = 113;
  renderer.setOrientation(GfxRenderer::Orientation::Portrait);
  reject = false;
}

extern "C" void update(bool install, int completed, bool remember) {
  installOk = install;
  transferredRows = completed;
  activity->accept = remember;
  assert(renderer.displayedSource()->withPresentationRows(
      [](void*, PresentationRows& rows) {
        uint8_t row[residentpanel::maxStride]{};
        assert(rows.paintRows(row, 7, 1));
        const auto bounds = BaseTheme::popupBounds(renderer, SECOND);
        const bool handled =
            rows.popup(rows.owner, {nullptr, bounds, 75, [](const GfxRenderer&) { events += " refresh"; }});
        events += handled ? " handled" : " refused";
      },
      nullptr));
  events += " saved=" + std::to_string(activity->labels.progress[1]);
  flush("live");
}

extern "C" void end_activity() {
  renderer.displayed = nullptr;
  activity.reset();
  renderer.setOrientation(GfxRenderer::Orientation::Landscape);
  flush("exit");
}

extern "C" void change_width(bool fail) {
  flush("message");
  renderer.measured = 177;
  reject = fail;
}

extern "C" void finish() {
  assert(!activity && page.state == Page::State::Released);
  assert(renderer.getOrientation() == GfxRenderer::Orientation::Landscape);
  flush("repeat");
}
