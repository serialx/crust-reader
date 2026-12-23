// Drive the shipping XTC page and the same file over the Rust rows through equal scripts.
#include <cctype>

#include "World.h"

GfxRenderer renderer;
std::atomic<uint32_t> fontTableGeneration{1};
static bool switched, armed;

// Only nothrow allocations and the Rust heap belong to the firmware code under test.
static struct {
  void* data;
  size_t bytes;
  bool fixed;
} blocks[64];
static unsigned held() {
  unsigned count = 0;
  for (const auto& block : blocks) count += block.data != nullptr;
  return count;
}
// Both languages must request equal sizes on one host, so the comparison keeps them all. The size
// of a host object also depends on the compiler: its pointers, its containers, and the cookie
// before an array. "~" marks such a size, and recorded() leaves it out of the golden trace.
static void note(const char* what, size_t bytes, bool fixed) { trace << what << (fixed ? "" : "~") << bytes; }
static std::string recorded(const std::string& text) {
  std::string out;
  for (size_t i = 0; i < text.size(); ++i) {
    out += text[i];
    if (text[i] != '~') continue;
    out.replace(out.size() - 1, 1, "object");
    while (i + 1 < text.size() && std::isdigit(static_cast<unsigned char>(text[i + 1]))) ++i;
  }
  return out;
}
extern "C" bool p20_armed() { return armed; }
extern "C" void* p20_allocate(size_t bytes, bool fixed) {
  CHECK(armed);
  note(" new ", bytes, fixed);
  if (fails(counts.deny, script.deny, script.denials)) {
    trace << " denied";
    return nullptr;
  }
  void* data = std::malloc(bytes);
  // No owner may rely on zeroed memory that the other language does not promise.
  memset(data, 0xa5, bytes);
  for (auto& block : blocks) {
    if (block.data) continue;
    block = {data, bytes, fixed};
    return data;
  }
  std::abort();
}
extern "C" bool p20_free(void* data) {
  for (auto& block : blocks) {
    if (!data || block.data != data) continue;
    block.data = nullptr;
    note(" free ", block.bytes, block.fixed);
    std::free(data);
    return true;
  }
  return false;
}
// The firmware fixes the list frame block and the strip.
static void* request(size_t bytes) {
  return p20_allocate(bytes, bytes == sizeof(ListBandPresentation) || bytes == size_t(residentpanel::bandBytes()));
}
void* operator new(size_t bytes, const std::nothrow_t&) noexcept { return request(bytes); }
void* operator new[](size_t bytes, const std::nothrow_t&) noexcept { return request(bytes); }
void operator delete(void* data) noexcept {
  if (!p20_free(data)) std::free(data);
}
void operator delete(void* data, size_t) noexcept { operator delete(data); }
void operator delete[](void* data) noexcept { operator delete(data); }
void operator delete[](void* data, size_t) noexcept { operator delete(data); }

extern "C" bool xp_ui_plan_replay(const XpUiPlan* plan, const XpGlyphTarget* t) {
  const int first = t->originY, end = first + t->rows;
  for (int y = std::max(20, first); y < std::min(24, end); ++y)
    for (int x = 0; x < t->stride; ++x) t->buffer[(y - first) * t->stride + x] = hash(plan->seed, x + t->orientation);
  return true;
}
extern "C" size_t p20_view(const XpUiBootLayout*, const XpUiBootMetrics*, XpUiCommand*, size_t);
extern "C" uint8_t xp_ui_boot_view(const XpUiBootLayout* layout, const XpUiBootMetrics* metrics,
                                   const XpUiBuffer* buffer, XpUiScene* out) {
  const size_t used = p20_view(layout, metrics, buffer->commands, buffer->command_capacity);
  *out = {buffer->commands, nullptr, nullptr, 1, uint16_t(used), 0, 0, layout->refresh, 0};
  return used != 0;
}

#include "components/ReaderActionPresentation.h"
//
#include "components/ReaderActionPresentation.cpp"
#include "components/ResidentImageFrame.cpp"
#include "list.cpp.inc"
#include "native.inc"

static void show(const char* what, PresentationRows& rows);
extern "C" {
bool xp_xtc_replay(void*, PresentationSource::Use, void*, DetachedRows*, bool);
void* p20_open(bool switched);
void* p20_owner(void*);
int32_t p20_turn(void*, uint32_t index, uint8_t depth, bool half);
void p20_forget(void*);
void p20_close(void*);
void p20_operation(uint8_t kind, uint32_t value, bool half);

void p20_note(const char* text, int32_t value) { trace << ' ' << text << ' ' << value; }
uint8_t p20_decode() { return fails(counts.decode, script.decode, script.decodes) ? script.code : 0; }
bool p20_raster() { return !fails(counts.raster, script.raster); }
bool p20_mask() { return !fails(counts.mask, script.mask); }
bool p20_exists() { return !script.lost; }
uint32_t p20_content(uint32_t index) { return hash(script.rewrite, index); }
uint32_t p20_identity() { return hash(5, script.identity); }
bool p20_title(const char** out) {
  static const char title[] = "Chapter";
  out[0] = title;
  reinterpret_cast<size_t*>(out)[1] = script.untitled ? 0 : 7;
  return script.status;
}
const char* p20_label() { return "Page load error"; }
uint8_t p20_clock() { return ++clockSamples; }
bool p20_inverted() { return script.inverted; }
void p20_geometry(size_t* out) {
  out[0] = residentpanel::width();
  out[1] = residentpanel::height();
  out[2] = residentpanel::stride();
  out[3] = residentpanel::first();
  out[4] = residentpanel::firstRows();
}
bool p20_target(XpGlyphTarget* out) {
  *out = pageGlyphs();
  return !fails(counts.snapshot, script.snapshot);
}
void p20_page_target(XpGlyphTarget* out) { *out = pageGlyphs(); }
bool p20_source(XpDisplaySource* source) { return display.setResidentTextSource(source); }
void p20_abandon() { display.abandonResidentText(); }
void p20_publish(void* owner, PresentationSource::Replay replay) { renderer.publishPresentation(owner, replay); }
bool p20_actions(void* owner, PresentationSource::Replay root, PresentationSource::Replay page,
                 const ReaderActionLabels* labels, ReaderActionPresentation::Remember remember,
                 PresentationSource::Use use, void* context, DetachedRows* out, bool repeat) {
  return ReaderActionPresentation::replay(renderer, {owner, root}, page, *labels, remember, use, context, out, repeat);
}
int32_t p20_screen(int16_t* screen, int16_t* line) {
  screen[0] = renderer.getScreenWidth();
  screen[1] = renderer.getScreenHeight();
  *line = renderer.getLineHeight(UI_12_FONT_ID);
  return UI_12_FONT_ID;
}
int32_t p20_width(const char* text, int32_t font, uint8_t style) { return renderer.getTextWidth(font, text, style); }
void xp_native_splash_adopt(DetachedRows* out, void* owner, const DetachedRows::Operations* operations) {
  out->adopt(owner, *operations);
}
// The list service that Rust already owns for the start screens. It records the scene it gets.
bool p20_list(const XpUiCommand* commands, size_t count, const char* label, PresentationSource::Use use, void* context,
              DetachedRows* out) {
  const XpUiScene scene{commands, nullptr, nullptr, 1, uint16_t(count), 0, 0, XP_UI_FAST, 0};
  const XpUiPaint paint{&label, nullptr, nullptr,
                        [](void*, uint32_t h, uint32_t g) -> uint8_t { return h == XP_UI_BOOT_ERROR && g == 1; },
                        nullptr};
  auto capture = [](void* p, ListBandPresentation& frame, const XpUiCommand& command, XpUiRect clip) {
    return frame.text(command, clip, *static_cast<const char**>(p));
  };
  if (use || out) {
    auto frame = makeUniqueNoThrow<ListBandPresentation>(renderer, scene);
    return frame && frame->prepare(paint, capture, true) &&
           ListBandPresentation::deliver(std::move(frame), use, context, out);
  }
  auto* frame = prepareXtcError(scene, paint, capture);
  if (!frame) return false;
  p20_operation(1, 0, false);
  releaseFrame(frame);
  return true;
}
void* xp_native_simple_band_prepare(XpSimpleScreen screen, const void* value, size_t, const XpUiScene*,
                                    const XpUiPaint*, void* operands) {
  CHECK(!switched && screen == XP_SIMPLE_XTC_ERROR);
  return xtcError(static_cast<const char*>(value), operands);
}
void xp_native_simple_band_release(void* frame) {
  CHECK(!switched);
  releaseFrame(frame);
}
}

// Read the bands in panel order and record their digest.
template <class Band>
static void panel(const char* what, Band band) {
  std::vector<uint8_t> strip(residentpanel::bandBytes());
  uint32_t sum = 0;
  trace << ' ' << what;
  auto one = [&](int first, int rows) {
    std::fill(strip.begin(), strip.end(), 0x5a);
    if (!band(strip.data(), first, rows)) {
      trace << " refused@" << first;
      return false;
    }
    const auto end = strip.begin() + rows * residentpanel::stride();
    for (auto it = strip.begin(); it != end; ++it) sum = sum * 31 + *it;
    CHECK(std::all_of(end, strip.end(), [](uint8_t byte) { return byte == 0x5a; }));
    return true;
  };
  const int last = residentpanel::lastBandStart(residentpanel::height());
  bool ok = true;
  for (int at = 0; ok && at <= last; at += residentpanel::bandRows) {
    const int first = residentpanel::forward() ? at : last - at;
    ok = one(first, std::min(residentpanel::bandRows, residentpanel::height() - first));
  }
  // Consumers also read short windows that do not start at a band.
  if (ok) ok = one(37, 3);
  if (ok) trace << " #" << std::hex << sum << std::dec;
}
static void show(const char* what, PresentationRows& rows) {
  CHECK(!rows.redrawScratch);
  panel(what, [&](uint8_t* out, int first, int count) { return rows.paintRows(out, first, count); });
  uint8_t byte;
  const int height = residentpanel::height();
  // Requests outside the page.
  for (const auto& [out, first, count] : {std::tuple<uint8_t*, int, int>{nullptr, 0, 1},
                                          {&byte, -1, 1},
                                          {&byte, 0, 0},
                                          {&byte, 0, height + 1},
                                          {&byte, height, 1},
                                          {&byte, 0, -4}})
    CHECK(!rows.paintRows(out, first, count));
}

// A panel operation. The kinds are those of render_resources/physical.rs.
void p20_operation(uint8_t kind, uint32_t value, bool half) {
  trace << "\n     op " << int(kind) << ' ' << value << (half ? " half" : "");
  // Every update forgets the displayed source, then reads the installed one.
  if (kind == 1 || kind == 3) renderer.publishPresentation(nullptr);
  auto* s = display.source;
  const int plane = kind == 15 ? 1 : kind == 16 ? 2 : 0;
  if (!s || !(plane || (!script.idle && (kind == 1 || kind == 3)))) return;
  if (script.reads) {
    const uint16_t first = residentpanel::first(), rows = residentpanel::firstRows(), all = residentpanel::height();
    std::vector<uint8_t> other(residentpanel::bandBytes());
    const auto ask = [&](uint8_t* out, uint16_t y, uint16_t n) { trace << " ask " << s->paint(s->ctx, out, y, n); };
    switch (script.reads) {
      case 1:
        ask(other.data(), first, rows);
        break;
      case 2:
        ask(s->scratch, first, 0);
        break;
      case 3:
        ask(s->scratch, 0, 81);
        break;
      case 4:
        ask(s->scratch, all - 8, 9);
        break;
      case 5:
        ask(s->scratch, 160, 80);
        break;
      case 6:
        ask(s->scratch, first, rows - 1);
        break;
      default:
        ask(s->scratch, first, rows);  // The first band is read twice.
    }
  }
  const auto* planes = reinterpret_cast<const XpDisplayPlaneSource*>(s);
  const bool gray = script.planes && s->struct_size == sizeof(*planes);
  panel(gray ? "plane" : "panel", [&](uint8_t* out, int first, int rows) {
    if (gray) return planes->paint_plane(s->ctx, out, first, rows, plane) == XP_DISPLAY_OK;
    if (s->paint(s->ctx, s->scratch, first, rows) != XP_DISPLAY_OK) return false;
    memcpy(out, s->scratch, rows * residentpanel::stride());
    return true;
  });
}

// A popup over the page, holding its source by address.
class Overlay final : public OwnedPresentation {
 public:
  explicit Overlay(const PresentationSource* parent) : OwnedPresentation(parent) {}

 private:
  ~Overlay() override { trace << " drop-overlay"; }
  bool rows(Use use, void* context, DetachedRows* detached, bool repeat) override {
    return root() && root()->replay(root()->owner, use, context, detached, repeat);
  }
};
static int foreign;
static bool foreignReplay(void*, PresentationSource::Use, void*, DetachedRows*, bool) {
  trace << " foreign";
  return false;
}

enum Op : uint8_t {
  Turn,     // argument: page + 8 for gray + 16 for a half refresh
  Forget,   // the reader leaves the page
  Close,    // the reader exits
  Live,     // screenshot or popup visitor
  Capture,  // argument 0 once, 1 repeat, 2 changed source allowed, 3 both
  Prepare,  // of the capture
  Read,     // of the capture
  Release,  // pixels of the capture
  Drop,     // the capture
  Message,  // argument 0 to 2 text, 3 progress elsewhere, 10 and more progress
  Cover,    // argument 0 puts an overlay on top, 1 removes it
  Foreign,  // another screen publishes itself
};
static const char* const names[] = {"turn", "forget",  "close", "live",    "capture", "prepare",
                                    "read", "release", "drop",  "message", "cover",   "foreign"};
struct Step {
  Op op;
  int argument = 0;
  Script script{};
};
struct Case {
  std::string name;
  std::vector<Step> steps;
};
// 0: X3 panel, 1: X4 from the top, 2: X4 from the bottom.
static void board(int kind) {
  using C = BoardConfig::DisplayController;
  BoardConfig::ACTIVE =
      kind ? BoardConfig::Board{800, 480, kind == 1 ? C::SSD1677 : C::UC8179} : BoardConfig::Board{792, 528, C::UC8253};
}

static void describe(void* owner, const PresentationSource* source) {
  if (!source) {
    trace << "none";
  } else if (OwnedPresentation::from(source)) {
    trace << "overlay over ";
    describe(owner, OwnedPresentation::from(source)->root());
  } else if (source->owner == &foreign) {
    trace << "foreign";
  } else {
    CHECK(source->owner == owner && renderer.direct(source));
    CHECK(source->replay == (switched ? xp_xtc_replay : XtcSource::replay));
    trace << "page";
  }
}
static void message(int argument) {
  static const char* const texts[] = {"Note", "Second", "RAM label"};
  static const char* last = texts[0];
  const bool text = argument < 3;
  if (text) last = texts[argument];
  auto box = BaseTheme::popupBounds(renderer, last);
  if (argument == 3) ++box.x;
  const PopupRequest request{text ? last : nullptr, box, std::max(argument - 10, 0),
                             [](const GfxRenderer&) { p20_operation(1, 0, false); }};
  struct Submission {
    const PopupRequest& request;
    bool drawn;
  } update{request, false};
  if (const auto* source = renderer.presentationSource())
    source->withPresentationRows(
        [](void* raw, PresentationRows& rows) {
          auto& update = *static_cast<Submission*>(raw);
          update.drawn = rows.popup && rows.popup(rows.owner, update.request);
        },
        &update);
  trace << (update.drawn ? " drawn" : " transient");
}

static std::string run(const Case& c, int kind, bool rust) {
  trace.str("");
  switched = rust;
  clockSamples = 0;
  board(kind);
  play({});
  void* reader = p20_open(rust);
  void* owner = p20_owner(reader);
  std::unique_ptr<DetachedRows> capture;
  const auto close = [&] {
    // The session dies with its record. Only detached rows remain.
    p20_forget(reader);
    armed = false;
    p20_close(reader);
    armed = true;
    reader = nullptr;
  };
  trace.str("");
  armed = true;
  for (const auto& step : c.steps) {
    play(step.script);
    trace << "\n   " << names[step.op] << ' ' << step.argument << ':';
    const auto* source = renderer.displayedSource();
    switch (step.op) {
      case Turn:
        if (reader) {
          const int result = p20_turn(reader, step.argument & 3, step.argument & 8 ? 2 : 1, step.argument & 16);
          trace << (result == 2 ? " shown" : result ? " error" : " refused");
        }
        break;
      case Forget:
        if (reader) p20_forget(reader);
        break;
      case Close:
        if (reader) close();
        break;
      case Live:
        if (source)
          trace << (source->withPresentationRows([](void*, PresentationRows& rows) { show("rows", rows); }, nullptr)
                        ? " lent"
                        : " refused");
        break;
      case Capture:
        if (!capture) capture = std::make_unique<DetachedRows>();
        capture->allowChangedSource = step.argument & 2;
        capture->forSleep = !(step.argument & 2);  // The neighbour of the flag that Rust reads.
        if (source) trace << (source->captureDetachedRows(*capture, step.argument & 1) ? " captured" : " refused");
        trace << (*capture ? " held" : " empty") << (capture->canReleasePixels() ? " repeat" : "")
              << (capture->allBandsPrepared() ? " all" : "") << ' ' << capture->planBytes()
              << (capture->redrawScratch() ? " scratch" : "");
        break;
      case Prepare:
        if (capture) trace << (capture->prepare() ? " ready" : " refused") << (*capture ? "" : " empty");
        break;
      case Read:
        // Consumers prepare rows before they read them. The shipping band() asserts that a page
        // which was opened can be painted, so this step refuses no rows.
        script.raster = 0;
        if (capture && *capture && capture->prepare())
          panel("bands", [&](uint8_t* out, int first, int count) {
            const auto* data = capture->band(first, count);
            if (data) memcpy(out, data, count * residentpanel::stride());
            return data != nullptr;
          });
        break;
      case Release:
        if (capture) trace << (capture->releasePixels() ? " released" : " kept");
        break;
      case Drop:
        capture.reset();
        break;
      case Message:
        message(step.argument);
        break;
      case Cover:
        if (step.argument == 0) {
          auto* overlay = new Overlay(renderer.presentationSource());
          renderer.publishPresentation(overlay);
          overlay->release();
        } else if (auto* overlay = OwnedPresentation::from(source)) {
          renderer.publishPresentation(overlay->root());
        }
        break;
      case Foreign:
        renderer.publishPresentation(&foreign, foreignReplay);
        break;
    }
    trace << " -> ";
    describe(owner, renderer.displayedSource());
    // The rows of a closed reader must not stay published, except under a popup that the exit drops.
    if (!reader && renderer.presentationSource() && renderer.presentationSource()->owner == owner) {
      std::fprintf(stderr, "%s: a closed reader is still published\n%s\n", c.name.c_str(), trace.str().c_str());
      std::abort();
    }
    CHECK(!display.source);
  }
  play({});
  trace << "\n   end:";
  renderer.publishPresentation(nullptr);
  if (reader) close();
  capture.reset();
  armed = false;
  if (held()) {
    std::fprintf(stderr, "%s: %u blocks leaked\n%s\n", c.name.c_str(), held(), trace.str().c_str());
    std::exit(1);
  }
  return trace.str();
}

static uint64_t digest_ = 14695981039346656037u;
static unsigned cases;
static std::string check(const Case& c, int kind) {
  const auto native = run(c, kind, false), rust = run(c, kind, true);
  if (native != rust) {
    std::fprintf(stderr, "%s on board %d\nC++ %s\nRust%s\n", c.name.c_str(), kind, native.c_str(), rust.c_str());
    std::exit(1);
  }
  const auto golden = recorded(native);
  for (unsigned char byte : golden) digest_ = (digest_ ^ byte) * 1099511628211u;
  ++cases;
  return golden;
}
static Script with(void (*change)(Script&), Script s = {}) {
  change(s);
  return s;
}
constexpr int Gray = 8, Half = 16;

static std::vector<Case> directed() {
  const Script bar = with([](Script& s) { s.status = true; });
  const Script planes = with([](Script& s) { s.planes = true; });
  const Script inverted = with([](Script& s) { s.inverted = s.status = true; });
  const Script changed = with([](Script& s) { s.rewrite = 7; });
  const Script replaced = with([](Script& s) { s.identity = 7; });
  const Script lost = with([](Script& s) { s.lost = true; });
  const Script turned = with([](Script& s) { s.orientation = 3; });
  const Script damaged = with([](Script& s) { s.decode = 1; });
  const Script shortage = with([](Script& s) { s.decode = 1, s.code = 2; });
  const Script empty = with([](Script& s) { s.deny = 1, s.denials = 99; });
  const Script mask = with([](Script& s) { s.mask = 1; });
  const auto denied = [](unsigned at, Script s = {}) {
    s.deny = at;
    return s;
  };
  const auto reads = [](unsigned kind) {
    Script s;
    s.reads = kind;
    s.status = kind & 1;
    return s;
  };
  return {
      {"mono: page, status bar, half refresh, visitor",
       {{Turn}, {Live}, {Turn, 1, bar}, {Live}, {Turn, 2 + Half, bar}, {Live}}},
      {"mono: the status bar repaints the first band",
       {{Turn, 0, bar}, {Turn, 1, with([](Script& s) { s.status = s.planes = true; })}, {Live}}},
      {"gray: passes through the feed", {{Turn, Gray}, {Live}, {Turn, 1 + Gray + Half}, {Live}}},
      {"gray: passes through the planes", {{Turn, Gray, planes}, {Turn, 1 + Gray + Half, planes}, {Live}}},
      {"gray: the base update reads nothing",
       {{Turn, Gray, with([](Script& s) { s.idle = true; })},
        {Turn, 1 + Gray + Half, with([](Script& s) { s.idle = s.planes = true; })},
        {Live}}},
      {"inverted: mono, gray and planes",
       {{Turn, 0, inverted},
        {Live, 0, inverted},
        {Turn, 1 + Gray, inverted},
        {Turn, 2 + Gray, with([](Script& s) { s.inverted = s.planes = true; })},
        {Capture, 1, inverted},
        {Read, 0, inverted}}},
      {"feed: wrong strip, no rows, too many rows",
       {{Turn, 0, reads(1)}, {Turn, 1, reads(2)}, {Turn, 2, reads(3)}, {Live}}},
      {"feed: outside the panel, other first band, short first band",
       {{Turn, 0, reads(4)}, {Turn, 1, reads(5)}, {Turn, 2, reads(6)}, {Live}}},
      {"feed: first band twice", {{Turn, 0, reads(7)}, {Turn, 1 + Gray, reads(7)}, {Live}}},
      {"feed: rows refused during the transfer",
       {{Turn, 0, with([](Script& s) { s.raster = 3; })},
        {Live},
        {Turn, Gray, with([](Script& s) { s.raster = 12; })},
        {Live},
        {Turn, Gray, with([](Script& s) { s.raster = 3, s.planes = true; })}}},
      {"detached: once and repeat",
       {{Turn, 0, bar},
        {Capture},
        {Prepare},
        {Read},
        {Release},
        {Read},
        {Drop},
        {Capture, 1},
        {Prepare},
        {Prepare},
        {Read},
        {Release},
        {Prepare},
        {Read}}},
      {"detached: rows outlive the reader",
       {{Turn, 0, bar}, {Capture, 1}, {Close}, {Prepare}, {Read}, {Release}, {Read}, {Drop}}},
      {"detached: no title", {{Turn, 0, with([](Script& s) { s.status = s.untitled = true; })}, {Capture, 1}, {Read}}},
      {"changed: other bytes",
       {{Turn, 0, bar},
        {Live, 0, changed},
        {Capture, 1},
        {Prepare, 0, changed},
        {Capture, 3},
        {Prepare, 0, changed},
        {Read, 0, changed}}},
      {"changed: another file with equal bytes",
       {{Turn}, {Live, 0, replaced}, {Capture}, {Prepare, 0, replaced}, {Capture, 2}, {Read, 0, replaced}, {Live}}},
      {"changed: between two readings",
       {{Turn},
        {Capture, 1},
        {Read},
        {Release},
        {Prepare, 0, replaced},
        {Capture, 3},
        {Read},
        {Release},
        {Read, 0, changed}}},
      {"lost file and damaged page",
       {{Turn},
        {Live, 0, lost},
        {Live, 0, damaged},
        {Capture, 1, lost},
        {Prepare, 0, lost},
        {Capture, 1},
        {Prepare, 0, shortage},
        {Live}}},
      {"turned screen", {{Turn, 0, bar}, {Live, 0, turned}, {Capture, 1, turned}, {Read, 0, turned}, {Live}}},
      {"status mask refused",
       {{Turn, 0, mask}, {Turn, 0, bar}, {Live, 0, mask}, {Capture, 1, mask}, {Capture, 1}, {Read}}},
      {"rollback: page without memory keeps the last one",
       {{Turn, 0, bar}, {Turn, 1, empty}, {Live}, {Capture, 1}, {Read}, {Turn, 1, denied(1)}, {Live}}},
      {"rollback: read shortage once and twice",
       {{Turn},
        {Turn, 1, shortage},
        {Live},
        {Turn, 2, with([](Script& s) { s.decode = 1, s.decodes = 2, s.code = 2; })},
        {Live}}},
      {"rollback: refused strip, first band and source",
       {{Turn},
        {Turn, 1, denied(3)},
        {Turn, 2, with([](Script& s) { s.raster = 1; })},
        {Turn, 1, with([](Script& s) { s.install = 1; })},
        {Live}}},
      {"rollback: refused status bar",
       {{Turn}, {Turn, 1, with([](Script& s) { s.status = true, s.mask = 1; })}, {Turn, 2, denied(3, bar)}, {Live}}},
      {"rollback: wrong render target",
       {{Turn},
        {Turn, 1, with([](Script& s) { s.targets = 1; })},
        {Turn, 1, with([](Script& s) { s.targets = 5; })},
        {Turn, 1, with([](Script& s) { s.targets = 7; })},
        {Turn, 1, with([](Script& s) { s.snapshot = 1; })},
        {Live, 0, with([](Script& s) { s.targets = 7; })},
        {Live, 0, with([](Script& s) { s.targets = 4; })},
        {Live, 0, with([](Script& s) { s.snapshot = 1; })},
        {Capture, 1, with([](Script& s) { s.targets = 6; })},
        {Capture, 1, with([](Script& s) { s.snapshot = 1; })},
        {Live}}},
      {"refused rows of a visitor",
       {{Turn}, {Live, 0, denied(5)}, {Live, 0, denied(4)}, {Live, 0, with([](Script& s) { s.raster = 2; })}, {Live}}},
      {"refused capture keeps the held one",
       {{Turn, 0, bar}, {Capture, 1}, {Capture, 1, denied(1)}, {Capture, 1, denied(2)}, {Capture, 1, empty}, {Read}}},
      {"error: page, visitor and capture",
       {{Turn},
        {Turn, 1, damaged},
        {Live},
        {Capture},
        {Prepare},
        {Read},
        {Capture, 1},
        {Release},
        {Read},
        {Close},
        {Read}}},
      {"error: inverted", {{Turn, 1, with([](Script& s) { s.decode = 1, s.inverted = true; })}, {Live, 0, inverted}}},
      {"error: refused scene, frame, plan and source",
       {{Turn},
        {Turn, 1, with([](Script& s) { s.decode = 1, s.decodes = 2, s.width = -300; })},
        {Turn, 1, with([](Script& s) { s.decode = 1, s.decodes = 2, s.width = 40000; })},
        {Turn, 1, with([](Script& s) { s.decode = 1, s.decodes = 2, s.deny = 2, s.denials = 9; })},
        {Turn, 1, with([](Script& s) { s.decode = 1, s.deny = 3; })},
        {Turn, 1, with([](Script& s) { s.decode = 1, s.deny = 4; })},
        {Turn, 1, with([](Script& s) { s.decode = 1, s.install = 1; })},
        {Turn, 1, with([](Script& s) { s.decode = 1, s.list = 1; })},
        {Live}}},
      {"error: refused replay",
       {{Turn, 1, damaged},
        {Live, 0, denied(1)},
        {Live, 0, denied(2)},
        {Capture, 1, denied(3)},
        {Capture, 1, denied(4)},
        {Live},
        {Turn},
        {Live}}},
      {"messages: two, progress, replay and capture",
       {{Turn, 0, bar}, {Message},    {Live},       {Message, 1}, {Message, 10}, {Message, 60}, {Message, 30},
        {Message, 111}, {Message, 3}, {Message, 2}, {Live},       {Capture},     {Read},        {Release},
        {Capture, 1},   {Read},       {Release},    {Read},       {Close},       {Read}}},
      {"messages: a new page drops them", {{Turn}, {Message}, {Turn, 1}, {Live}, {Capture, 1}, {Read}}},
      {"messages: label in RAM, refused and over a changed file",
       {{Turn},
        {Message, 2},
        {Turn},
        {Message, 0, empty},
        {Message, 0, with([](Script& s) { s.popup = 1; })},
        {Message, 0, with([](Script& s) { s.install = 1; })},
        {Message, 0, replaced},
        {Live}}},
      {"messages: changed file in a capture",
       {{Turn}, {Message}, {Capture, 1, replaced}, {Capture, 3, replaced}, {Read}, {Release}, {Prepare, 0, lost}}},
      {"messages: over the error page",
       {{Turn, 1, damaged}, {Message}, {Live}, {Capture, 1}, {Read}, {Release}, {Read}}},
      {"overlay: page below, then removed", {{Turn}, {Cover}, {Live}, {Capture, 1}, {Read}, {Cover, 1}, {Live}}},
      {"overlay: reader leaves", {{Turn}, {Cover}, {Forget}, {Live}, {Turn, 1}, {Live}, {Close}, {Live}}},
      {"forget: page, other screen, nothing",
       {{Forget}, {Turn}, {Forget}, {Live}, {Turn, 1}, {Foreign}, {Forget}, {Live}, {Turn}, {Close}, {Live}}},
  };
}

static uint32_t next() {
  static uint32_t state = 0x2020;
  state ^= state << 13;
  state ^= state >> 17;
  state ^= state << 5;
  return state;
}
static Script randomScript() {
  Script s;
  const auto rare = [](uint32_t usual, uint32_t from, uint32_t range) {
    return next() % 8 ? usual : from + next() % range;
  };
  s.deny = rare(0, 1, 12);
  s.denials = rare(1, 1, 9);
  s.decode = rare(0, 1, 2);
  s.decodes = 1 + next() % 3;
  s.code = 1 + next() % 2;
  s.raster = rare(0, 1, 20);
  s.mask = rare(0, 1, 2);
  s.install = rare(0, 1, 2);
  s.popup = rare(0, 1, 2);
  s.list = rare(0, 1, 2);
  s.snapshot = rare(0, 1, 2);
  s.targets = rare(0, 1, 7);
  s.reads = rare(0, 1, 7);
  s.orientation = rare(0, 1, 3);
  s.rewrite = rare(0, 1, 2);
  s.identity = rare(0, 1, 2);
  s.lost = next() % 12 == 0;
  s.planes = next() % 2;
  s.idle = next() % 6 == 0;
  s.status = next() % 2;
  s.untitled = next() % 4 == 0;
  s.inverted = next() % 4 == 0;
  return s;
}

int main() {
  for (const auto& c : directed()) {
    std::printf("%s%s\n", c.name.c_str(), check(c, 0).c_str());
    for (int kind : {1, 2}) check(c, kind);
  }
  // Every single refusal, and two or all from there, in the paths that show or read a page.
  for (unsigned at = 1; at < 16; ++at)
    for (uint32_t length : {1, 2, 99})
      for (unsigned shape = 0; shape < 16; ++shape) {
        Script s;
        s.deny = at;
        s.denials = length;
        s.status = shape & 1;
        s.decode = shape & 2 ? 1 : 0;  // The error page.
        s.planes = shape & 4;
        const int page = 1 + (shape & 8 ? Gray : 0);
        const Script usual = with([](Script& s) { s.status = true; });
        const Case all[]{
            {"refused turn", {{Turn, 0, usual}, {Turn, page, s}, {Live}, {Capture, 1}, {Read}}},
            {"refused visitor", {{Turn, page, usual}, {Live, 0, s}, {Message, 0, s}, {Live, 0, s}, {Live}}},
            {"refused capture",
             {{Turn, page, usual}, {Capture, int(shape & 3), s}, {Prepare, 0, s}, {Release}, {Read, 0, s}}},
            {"refused error page",
             {{Turn, page, with([](Script& s) { s.decode = 1; })}, {Live, 0, s}, {Capture, 1, s}, {Read}}},
            {"refused message",
             {{Turn, page, usual}, {Message}, {Message, 40, s}, {Capture, 1, s}, {Read}, {Release}, {Prepare, 0, s}}}};
        for (const auto& c : all) check(c, at % 3);
      }
  for (unsigned i = 0; i < 20000; ++i) {
    Case c;
    c.name = "random " + std::to_string(i);
    if (next() % 4) c.steps.push_back({Turn, int(next() % 4 + next() % 4 * 8), next() % 2 ? Script{} : randomScript()});
    for (unsigned n = 3 + next() % 10; n; --n) {
      const auto op = Op(next() % 12);
      // These end most of the walk, so keep them rare.
      if ((op == Close || op == Forget || op == Foreign) && next() % 3) continue;
      const int argument = op == Turn      ? int(next() % 4 + next() % 4 * 8)
                           : op == Message ? int(next() % 2 ? next() % 4 : 10 + next() % 103)
                           : op == Cover   ? int(next() % 2)
                                           : int(next() % 4);
      c.steps.push_back({op, argument, next() % 2 ? Script{} : randomScript()});
    }
    check(c, i % 3);
  }
  std::printf("%u cases, trace %016llx\n", cases, static_cast<unsigned long long>(digest_));
}
