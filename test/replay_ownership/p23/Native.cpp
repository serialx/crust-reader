// Drive the shipping viewer through scripts and record every physical call.
#include "World.h"

GfxRenderer renderer;

// Only nothrow allocations belong to the firmware code under test.
static struct {
  void* data;
  size_t bytes;
} blocks[64];
static unsigned held() {
  unsigned count = 0;
  for (const auto& block : blocks) count += block.data != nullptr;
  return count;
}
void* operator new(size_t bytes, const std::nothrow_t&) noexcept {
  const size_t shown = recorded ? recorded : bytes;
  recorded = 0;
  trace << " new " << shown;
  if (fails(counts.deny, script.deny, script.denials)) {
    trace << " denied";
    return nullptr;
  }
  void* data = std::malloc(bytes);
  // No owner may rely on zeroed memory that the other language does not promise.
  memset(data, 0xa5, bytes);
  for (auto& block : blocks) {
    if (block.data) continue;
    block = {data, shown};
    return data;
  }
  std::abort();
}
void* operator new[](size_t bytes, const std::nothrow_t& tag) noexcept { return operator new(bytes, tag); }
void operator delete(void* data) noexcept {
  for (auto& block : blocks) {
    if (!data || block.data != data) continue;
    block.data = nullptr;
    trace << " free " << block.bytes;
  }
  std::free(data);
}
void operator delete(void* data, size_t) noexcept { operator delete(data); }
void operator delete[](void* data) noexcept { operator delete(data); }
void operator delete[](void* data, size_t) noexcept { operator delete(data); }

#include "ViewerBands.cpp"
#include "components/ResidentImageFrame.cpp"

// The files on the card. A rewrite changes every one of them.
static uint32_t content(const uint8_t* path, size_t length) {
  uint32_t value = script.rewrite;
  for (size_t i = 0; i < length; ++i) value = hash(value, path[i]);
  return value;
}
static bool refreshing;
static void show(const char* what, PresentationSource::Use use, void* context);

// Detached actions keep the page and ask it for each band.
namespace nested {
static DetachedRows& page(void* p) { return *static_cast<DetachedRows*>(p); }
static constexpr DetachedRows::Operations once{[](void* p, int first, int count) { return page(p).band(first, count); },
                                               [](void* p) { delete &page(p); }};
static constexpr DetachedRows::Operations twice{once.band, once.release, [](void* p) { return page(p).prepare(); },
                                                [](void* p) { CHECK(page(p).releasePixels()); }};
}  // namespace nested
bool ReaderActionPresentation::replay(GfxRenderer& renderer, PresentationSource root, PresentationSource::Replay page,
                                      ReaderActionLabels labels, Remember remember, PresentationSource::Use use,
                                      void* context, DetachedRows* detached, bool repeat) {
  struct Active {
    GfxRenderer& renderer;
    PresentationSource root;
    ReaderActionLabels labels;
    Remember remember;
    PresentationSource::Use use;
    void* context;
    PresentationRows* page = nullptr;
    bool delivered = false;
  } active{renderer, root, labels, remember, use, context};
  if (!detached) {
    return page(
               root.owner,
               [](void* raw, PresentationRows& rows) {
                 auto& self = *static_cast<Active*>(raw);
                 self.page = &rows;
                 PresentationRows view{&self,
                                       [](void* p, uint8_t* out, int first, int count) {
                                         return static_cast<Active*>(p)->page->paintRows(out, first, count);
                                       },
                                       [](void* p, const PopupRequest& request) {
                                         auto& self = *static_cast<Active*>(p);
                                         trace << " action " << (request.message ? request.message : "progress") << ' '
                                               << request.progress;
                                         if (fails(counts.popup, script.popup, script.popups)) return false;
                                         auto next = self.labels;
                                         const unsigned at = !next.messages[0] ? 0 : 1;
                                         if (request.message) {
                                           if (next.messages[1]) return false;
                                           next.messages[at] = request.message;
                                         } else {
                                           if (!next.messages[0]) return false;
                                           next.progress[next.messages[1] ? 1 : 0] = request.progress;
                                         }
                                         show("action", nullptr, self.page);
                                         if (self.remember(self.root.owner, next))
                                           self.renderer.publishPresentation(self.root.owner, self.root.replay);
                                         return true;
                                       }};
                 self.use(self.context, view);
                 self.delivered = true;
               },
               &active, nullptr, false) &&
           active.delivered;
  }
  trace << " labels " << (labels.messages[0] ? labels.messages[0] : "-") << ' ' << int(labels.progress[0]) << ' '
        << (labels.messages[1] ? labels.messages[1] : "-") << ' ' << int(labels.progress[1]);
  if (!labels.messages[0]) return page(root.owner, nullptr, nullptr, detached, repeat);
  auto item = std::make_unique<DetachedRows>();
  item->allowChangedSource = detached->allowChangedSource;
  if (!page(root.owner, nullptr, nullptr, item.get(), repeat) || !item->prepare()) return false;
  const bool again = repeat && item->canReleasePixels();
  detached->adopt(item.release(), again ? nested::twice : nested::once);
  return true;
}

// Read the bands in panel order and record their digest.
template <class Band>
static void panel(const char* what, Band band) {
  std::vector<uint8_t> strip(residentpanel::stride() * residentpanel::bandRows);
  uint32_t sum = 0;
  trace << ' ' << what;
  auto one = [&](int first, int rows) {
    std::fill(strip.begin(), strip.end(), 0x5a);
    if (!band(strip.data(), first, rows)) {
      trace << " refused@" << first;
      return false;
    }
    const auto end = strip.begin() + rows * residentpanel::stride();
#ifdef VIEWER_PASSES
    // Row 24 reads many more panels, so it takes eight bytes in a step.
    uint64_t wide = sum;
    for (auto it = strip.begin(); it < end; it += 8) {
      uint64_t word = 0;
      memcpy(&word, &*it, std::min<size_t>(8, end - it));
      wide = (wide ^ word) * 0x9e3779b97f4a7c15u;
      wide ^= wide >> 32;
    }
    sum = wide;
#else
    for (auto it = strip.begin(); it != end; ++it) sum = sum * 31 + *it;
#endif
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
static void show(const char* what, PresentationSource::Use, void* context) {
  auto& rows = *static_cast<PresentationRows*>(context);
  panel(what, [&](uint8_t* out, int first, int count) { return rows.paintRows(out, first, count); });
}

extern "C" {
bool xp_viewer_white_replay(void*, PresentationSource::Use, void*, DetachedRows*, bool);
void* p23_open();
void* p23_owner(void*);
void p23_step(void*, uint8_t operation, int32_t argument);
void p23_close(void*);

void xp_viewer_packed_rows(const XpImageTarget*, int32_t, int32_t, int32_t, int32_t, const uint8_t*, uint8_t) {}
uint8_t* p23_allocate(size_t bytes) { return static_cast<uint8_t*>(operator new(bytes, std::nothrow)); }
void p23_free(uint8_t* data) { operator delete(data); }
int32_t p23_stride() { return residentpanel::stride(); }
void p23_target(XpGlyphTarget* out) {
  XpPageTarget page;
  renderer.pageTarget(page, false);
  *out = page.glyphs;
}
bool p23_raster(ViewerPage* page, const XpGlyphTarget* target) { return ViewerPage::logical(page, *target); }

void p23_note(const char* text) { trace << ' ' << text; }
bool p23_inverted() { return script.inverted; }
uint8_t p23_decode(const uint8_t*, size_t) {
  return fails(counts.decode, script.decode, script.decodes) ? script.code : 0;
}
bool p23_gray(const uint8_t* path, size_t length) { return content(path, length) & 1; }
ViewerPage* p23_pack(const uint8_t*, size_t, bool* shortage) {
  auto page = makeUniqueNoThrow<ViewerPage>();
  if (!page) *shortage = true;
  return page.release();
}
uint8_t p23_fill(ViewerPage* page, const uint8_t* path, size_t length) {
  trace << " decode";
  if (fails(counts.decode, script.decode, script.decodes)) return script.code;
  page->content = content(path, length);
  page->complete = true;
  return 0;
}
uint32_t p23_generation(const ViewerPage* page) { return hash(page->content, page->orientation); }
void p23_release(ViewerPage* page) { delete page; }
bool p23_diagnostic() { return true; }

// The services of passes.rs.
bool p24_install(XpDisplaySource* source) { return display.setResidentTextSource(source); }
void p24_abandon() { display.abandonResidentText(); }
bool p24_x4() { return BoardConfig::usesX4BandPath(); }
bool p24_raster(ViewerPage* page, const XpGlyphTarget* target, uint8_t pass) {
  return ViewerPage::raster(page, *target, pass);
}
void p24_panel(int32_t* out) {
  const int values[] = {residentpanel::width(), residentpanel::height(), residentpanel::first(),
                        residentpanel::firstRows()};
  std::copy(std::begin(values), std::end(values), out);
}

#ifdef VIEWER_PASSES
#include "Leaves.h"
#else
// Every panel update forgets the displayed source, then reads the installed one.
void p23_refresh(uint8_t kind, uint8_t mode) {
  trace << " refresh " << int(kind) << ' ' << int(mode);
  if (kind < 4 || kind == 6) renderer.publishPresentation(nullptr);
  if (display.source && kind < 6) {
    auto* s = display.source;
    CHECK(s->rows == residentpanel::bandRows);
    panel("panel", [&](uint8_t* out, int first, int rows) {
      if (first == 37) return memset(out, 0, rows * residentpanel::stride()) != nullptr;
      if (s->paint(s->ctx, s->scratch, first, rows) != XP_DISPLAY_OK) return false;
      memcpy(out, s->scratch, rows * residentpanel::stride());
      return true;
    });
  }
}
void p23_notice(const char* text, int32_t progress) {
  const XpUiRect box{};
  XpUiRect bounds = box;
  bool xp_native_popup_band(const uint8_t*, XpUiRect*, int32_t, bool, const void*);
  xp_native_popup_band(reinterpret_cast<const uint8_t*>(text), &bounds, progress, false, nullptr);
}
bool xp_native_popup_band(const uint8_t* message, XpUiRect*, int32_t percent, bool, const void* viewer) {
  static const int box[4]{};
  const PopupRequest request{reinterpret_cast<const char*>(message), reinterpret_cast<const Rect&>(box), percent,
                             [](const GfxRenderer&) {}};
  const auto* source = viewer ? static_cast<const PresentationSource*>(viewer) : renderer.presentationSource();
  struct Submission {
    const PopupRequest& request;
    bool drawn;
  } update{request, false};
  if (source)
    source->withPresentationRows(
        [](void* raw, PresentationRows& rows) {
          auto& update = *static_cast<Submission*>(raw);
          update.drawn = rows.popup && rows.popup(rows.owner, update.request);
        },
        &update);
  if (!update.drawn && !viewer) trace << " transient";
  return viewer ? update.drawn : true;
}
void* xp_native_dialog_begin(void* layout, const char* heading, const char* name, uint8_t selection, void* out) {
  if (layout || strcmp(heading, "Set?") || out) abort();
  trace << " dialog " << name << ' ' << int(selection);
  return makeUniqueNoThrow<ListBandPresentation>(renderer, XpUiScene{}).release();
}
void* xp_native_simple_band_prepare(int, const void*, size_t operation, const void*, const void*, void* operands) {
  return viewer::prepare(operands, operation) ? operands : nullptr;
}
#endif
bool p23_labels(void* owner, PresentationSource::Replay root, PresentationSource::Replay page,
                const ReaderActionLabels* labels, bool (*remember)(void*, const ReaderActionLabels&),
                PresentationSource::Use use, void* context, DetachedRows* detached, bool repeat) {
  return ReaderActionPresentation::replay(renderer, {owner, root}, page, *labels, remember, use, context, detached,
                                          repeat);
}
void xp_native_replay_publish(void* owner, PresentationSource::Replay replay) {
  renderer.publishPresentation(owner, replay);
}
void xp_native_source_publish(const PresentationSource* source) {
  CHECK(source);
  trace << " publish-white";
  renderer.publishPresentation(source);
}
void xp_native_source_forget(const void* owner) { renderer.forgetDirectPresentation(owner); }
void xp_native_splash_adopt(DetachedRows* out, void* owner, const DetachedRows::Operations* operations) {
  out->adopt(owner, *operations);
}
}

// A popup or a settings list over the viewer, holding its source by address.
class Overlay final : public OwnedPresentation {
 public:
  explicit Overlay(const PresentationSource* parent) : OwnedPresentation(LAYER, parent) {}
  ~Overlay() { trace << " drop-overlay"; }

 private:
  static bool rows(OwnedPresentation* self, Use use, void* context, DetachedRows* detached, bool repeat) {
    const auto* root = self->root();
    return root && root->replay(root->owner, use, context, detached, repeat);
  }
  static constexpr Operations LAYER{rows, destroy<Overlay>};
};
static int foreign;
static bool foreignReplay(void*, PresentationSource::Use, void*, DetachedRows*, bool) {
  trace << " foreign";
  return false;
}

enum Op : uint8_t {
  Show,
  Open,
  Select,
  Leave,
  Retry,
  Save,
  Live,       // screenshot or popup visitor
  Capture,    // argument 0 once, 1 repeat, 2 changed source allowed, 3 both
  Prepare,    // of the capture
  Read,       // of the capture
  Release,    // pixels of the capture
  Drop,       // the capture
  Message,    // argument 0 text, else progress
  Cover,      // argument 0 puts an overlay on top, 1 removes it, 2 a navigation handoff
  Foreign,    // another screen publishes itself
  Unpublish,  // argument 0 forgets, 1 ends a sleep loan
};
static const char* const names[] = {"show",    "open", "select",  "leave", "retry",   "save",  "live",    "capture",
                                    "prepare", "read", "release", "drop",  "message", "cover", "foreign", "unpublish"};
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
  } else if (source->replay == xp_viewer_white_replay) {
    trace << (renderer.direct(source) ? "direct " : "") << "white" << (source->owner ? " owned" : "");
  } else {
    trace << (renderer.direct(source) ? "direct " : "")
          << (source->owner == owner      ? "viewer"
              : source->owner == &foreign ? "foreign"
              : source->owner             ? "other"
                                          : "nobody");
  }
}

static std::string run(const Case& c, int kind) {
  trace.str("");
  board(kind);
  {
    std::string text;
    play({});
    void* viewer = p23_open();
    void* owner = p23_owner(viewer);
    bool open = true;
    std::unique_ptr<DetachedRows> capture;
    for (const auto& step : c.steps) {
      play(step.script);
      trace << "\n   " << names[step.op] << ' ' << step.argument << ':';
      const auto* source = renderer.displayedSource();
      switch (step.op) {
        case Show:
        case Open:
        case Select:
        case Leave:
        case Retry:
        case Save:
          if (open) p23_step(viewer, step.op, step.argument);
          if (step.op == Leave && open) {
            // The session dies with its record. Only detached rows and the blank source remain.
            p23_close(viewer);
            open = false;
          }
          break;
        case Live:
          if (source)
            trace << (source->withPresentationRows(
                          [](void* p, PresentationRows& rows) { show("rows", nullptr, &rows); }, nullptr)
                          ? " lent"
                          : " refused");
          break;
        case Capture: {
          if (!capture) capture = std::make_unique<DetachedRows>();
          capture->allowChangedSource = step.argument & 2;
          if (source) trace << (source->captureDetachedRows(*capture, step.argument & 1) ? " captured" : " refused");
          trace << (*capture ? " held" : " empty") << (capture->canReleasePixels() ? " repeat" : "")
                << (capture->allBandsPrepared() ? " all" : "") << ' ' << capture->planBytes()
                << (capture->redrawScratch() ? " scratch" : "");
          break;
        }
        case Prepare:
          if (capture) trace << (capture->prepare() ? " ready" : " refused") << (*capture ? "" : " empty");
          break;
        case Read:
          if (capture && *capture) {
            panel("bands", [&](uint8_t* out, int first, int count) {
              const auto* data = capture->band(first, count);
              if (data) memcpy(out, data, count * residentpanel::stride());
              return data != nullptr;
            });
          }
          break;
        case Release:
          if (capture) trace << (capture->releasePixels() ? " released" : " kept");
          break;
        case Drop:
          capture.reset();
          break;
        case Message:
          p23_notice(step.argument ? nullptr : "Note", step.argument);
          break;
        case Cover:
          if (step.argument == 0) {
            auto* overlay = new Overlay(renderer.presentationSource());
            renderer.publishPresentation(overlay);
            overlay->release();
          } else if (step.argument == 1) {
            if (auto* overlay = OwnedPresentation::from(source)) {
              const auto* root = overlay->root();
              renderer.publishPresentation(root);
            }
          } else {
            renderer.handoffPresentation(new Overlay(nullptr));
          }
          break;
        case Foreign:
          renderer.publishPresentation(&foreign, foreignReplay);
          break;
        case Unpublish:
          if (step.argument)
            renderer.endSleepUnderlay(&foreign);  // Only the sleep owner ends its loan.
          else
            renderer.forgetDirectPresentation(owner);
          break;
      }
      trace << " -> ";
      describe(owner, renderer.displayedSource());
      if (renderer.navigationOrigin()) trace << " origin";
      // The rows of a dead viewer must not stay published.
      if (!open) {
        const auto* root = renderer.presentationSource();
        CHECK(!root || root->owner != owner);
      }
      CHECK(!display.source);
    }
    play({});
    trace << "\n   end:";
    renderer.publishPresentation(&foreign, foreignReplay);
    renderer.publishPresentation(nullptr);
    if (open) p23_close(viewer);
    capture.reset();
  }
  if (held() || ViewerPage::live) {
    std::fprintf(stderr, "%s: %u blocks and %d images leaked\n%s\n", c.name.c_str(), held(), ViewerPage::live,
                 trace.str().c_str());
    std::exit(1);
  }
  return trace.str();
}

static uint64_t traceDigest = 14695981039346656037u;
static unsigned cases;
static std::string check(const Case& c, int kind) {
  const auto text = run(c, kind);
  for (unsigned char byte : text) traceDigest = (traceDigest ^ byte) * 1099511628211u;
  ++cases;
  return text;
}

template <class Change>
static Script with(Change change) {
  Script s;
  change(s);
  return s;
}

static uint32_t next() {
  static uint32_t state = 0x2323;
  state ^= state << 13;
  state ^= state >> 17;
  state ^= state << 5;
  return state;
}
static Script randomScript() {
  Script s;
  const auto rare = [](uint32_t usual, uint32_t from, uint32_t range) {
    return next() % 6 ? usual : from + next() % range;
  };
  s.deny = rare(0, 1, 8);
  s.denials = rare(1, 1, 9);
  s.decode = rare(0, 1, 5);
  s.decodes = 1 + next() % 3;
  s.code = 1 + next() % 2;
  s.hints = rare(0, 1, 3);
  s.raster = rare(0, 1, 9);
  s.popup = rare(0, 1, 5);
  s.popups = 1 + next() % 2;
  s.install = rare(0, 1, 3);
  s.frame = rare(0, 1, 4);
  s.orientation = rare(0, 1, 3);
  s.rewrite = rare(0, 1, 2);
  s.inverted = next() % 5 == 0;
#ifdef VIEWER_PASSES
  s.feed = rare(0, 1, 8) + 10 * (next() % 2);
#endif
  return s;
}

#ifdef VIEWER_PASSES
#include "Cases.h"
#else
static std::vector<Case> directed() {
  const auto denied = [](unsigned at) {
    Script s;
    s.deny = at;
    return s;
  };
  const Script changed = with([](Script& s) { s.rewrite = 7; });
  const Script turned = with([](Script& s) { s.orientation = 3; });
  const Script inverted = with([](Script& s) { s.inverted = true; });
  const Script masks = with([](Script& s) { s.hints = 1; });
  const Script lost = with([](Script& s) { s.decode = 1; });
  const Script empty = with([](Script& s) { s.deny = 1, s.denials = 99; });
  return {
      {"image: visitor, one capture, repeat capture",
       {{Show},
        {Live},
        {Capture},
        {Prepare},
        {Read},
        {Release},
        {Read},
        {Drop},
        {Capture, 1},
        {Prepare},
        {Read},
        {Release}}},
      {"image: rows outlive the viewer", {{Show}, {Capture, 1}, {Leave}, {Read}, {Prepare}, {Read}, {Drop}}},
      {"image: refused rows",
       {{Show},
        {Live, 0, with([](Script& s) { s.raster = 3; })},
        {Capture},
        {Read, 0, with([](Script& s) { s.raster = 1; })},
        {Read}}},
      {"image: refused allocations",
       {{Show},
        {Live, 0, denied(1)},
        {Capture, 0, denied(1)},
        {Capture, 0, denied(2)},
        {Capture, 0, denied(3)},
        {Capture, 1, denied(3)},
        {Capture},
        {Read}}},
      {"image: a refused capture keeps the held one",
       {{Show}, {Capture}, {Capture, 0, denied(3)}, {Read}, {Capture}, {Read}}},
      {"image: changed file",
       {{Show}, {Live, 0, changed}, {Capture, 0, changed}, {Capture, 2, changed}, {Capture, 3, changed}, {Live}}},
      {"image: turned screen", {{Show}, {Live, 0, turned}, {Capture, 1, turned}, {Live}}},
      {"image: refused hints", {{Show}, {Live, 0, masks}, {Capture, 0, masks}, {Live}}},
      {"image: lost file",
       {{Show},
        {Live, 0, lost},
        {Capture, 0, lost},
        {Live, 0, with([](Script& s) { s.decode = 2, s.code = 2; })},
        {Live}}},
      {"bitmap: lost and changed file",
       {{Open, 1}, {Live}, {Live, 0, lost}, {Capture, 1, changed}, {Capture, 1}, {Read}}},
      {"image: inverted", {{Show, 0, inverted}, {Live, 0, inverted}, {Capture, 1, inverted}, {Read, 0, inverted}}},
      {"image: messages",
       {{Show},
        {Message},
        {Live},
        {Message, 40},
        {Capture},
        {Prepare},
        {Read},
        {Drop},
        {Capture, 1},
        {Prepare},
        {Release},
        {Read},
        {Message, 0, denied(1)},
        {Message, 0, lost}}},
      {"blank: visitor, capture, repeat capture",
       {{Show},
        {Leave},
        {Live},
        {Capture},
        {Read},
        {Prepare},
        {Read},
        {Prepare},
        {Release},
        {Read},
        {Prepare},
        {Read},
        {Drop},
        {Capture, 1},
        {Drop}}},
      {"blank: refused allocations",
       {{Show},
        {Leave},
        {Capture, 1, denied(1)},
        {Capture, 1},
        {Prepare, 0, denied(1)},
        {Prepare},
        {Capture, 1},
        {Prepare},
        {Release},
        {Prepare, 0, denied(1)},
        {Read}}},
      {"blank: exit refused once and twice", {{Show}, {Leave, 0, denied(1)}, {Live}}},
      {"blank: exit refused twice keeps no viewer", {{Show}, {Leave, 0, empty}, {Live}, {Capture}}},
      {"blank: under an overlay and a new screen",
       {{Show},
        {Leave},
        {Cover},
        {Live},
        {Capture, 1},
        {Prepare},
        {Read},
        {Unpublish},
        {Unpublish, 1},
        {Foreign},
        {Live}}},
      {"blank: overlay removed", {{Show}, {Leave}, {Cover}, {Cover, 1}, {Live}, {Unpublish, 1}, {Live}}},
      {"blank: navigation handoff", {{Show}, {Cover, 2}, {Leave}, {Live}, {Foreign}}},
      {"image: under an overlay", {{Show}, {Cover}, {Live}, {Capture, 1}, {Read}, {Leave}, {Live}}},
      {"image: next and back",
       {{Show}, {Select, 1}, {Live}, {Open, 2}, {Live}, {Select, 0}, {Live}, {Capture}, {Read}}},
      {"rollback: shortage in the next bitmap once and twice",
       {{Show},
        {Select, 1, with([](Script& s) { s.decode = 8, s.code = 2; })},
        {Live},
        {Select, 0},
        {Select, 1, with([](Script& s) { s.decode = 8, s.decodes = 2, s.code = 2; })},
        {Live},
        {Capture},
        {Read}}},
      {"rollback: no memory for the next image",
       {{Show},
        {Select, 2, with([](Script& s) { s.deny = 5, s.denials = 2; })},
        {Live},
        {Capture, 1},
        {Read},
        {Select, 2},
        {Live}}},
      {"rollback: no memory at all", {{Show}, {Select, 2, empty}, {Live}, {Capture}, {Read}, {Select, 2}, {Live}}},
      {"rollback: popup refused twice",
       {{Show}, {Select, 1, with([](Script& s) { s.popup = 1, s.popups = 2; })}, {Live}, {Capture}, {Read}}},
      {"rollback: file replaced, then refused",
       {{Show},
        {Select, 1, with([](Script& s) { s.rewrite = 7, s.deny = 6, s.denials = 9; })},
        {Live},
        {Live, 0, changed},
        {Capture, 1, changed}}},
      {"uncommitted: first image refused", {{Show, 0, empty}, {Live}, {Capture}, {Show}, {Live}}},
      {"uncommitted: second image refused without restore",
       {{Show}, {Open, 2, empty}, {Live}, {Capture, 1}, {Message}}},
      {"diagnostic: visitor, capture and retry",
       {{Show, 0, lost},
        {Live},
        {Capture},
        {Live, 0, with([](Script& s) { s.frame = 1; })},
        {Retry},
        {Live},
        {Leave},
        {Live}}},
      {"diagnostic: refused, then retried",
       {{Show, 0, with([](Script& s) { s.decode = 1, s.frame = 1; })}, {Live}, {Retry}, {Live}}},
      {"save: white and confirmation",
       {{Show}, {Save, 2}, {Live}, {Save, 1, empty}, {Live}, {Capture}, {Leave}, {Live}}},
      {"save: shortage over white",
       {{Open, 1}, {Save, 2, with([](Script& s) { s.decode = 1, s.code = 2; })}, {Live}, {Capture}, {Message}}},
  };
}

// The rows alone, with and without a message. A lost partial page of a book still lends the
// native rows (RustEpubResources.cpp), so both owners must agree.
static std::string rows(int kind, bool rust, bool labels, bool live, unsigned bits) {
  trace.str("");
  board(kind);
  const auto white = rust ? xp_viewer_white_replay : ResidentImageFrame::replayWhite;
  ReaderActionLabels values;
  if (labels) values.messages[0] = "Loading";
  Script s;
  s.deny = bits & 3;
  play(s);
  DetachedRows out;
  trace << (ReaderActionPresentation::replay(
                renderer, {&foreign, foreignReplay}, white, values,
                [](void*, const ReaderActionLabels&) { return false; },
                [](void*, PresentationRows& rows) { show("rows", nullptr, &rows); }, nullptr, live ? nullptr : &out,
                bits & 4)
                ? " lent"
                : " refused");
  for (int pass = 0; !live && pass < 2; ++pass) {
    play({});
    trace << (out.prepare() ? " ready" : " empty");
    if (out)
      panel("bands", [&](uint8_t* dest, int first, int count) {
        const auto* data = out.band(first, count);
        if (data) memcpy(dest, data, count * residentpanel::stride());
        return data != nullptr;
      });
    trace << (out.releasePixels() ? " released" : " kept");
  }
  out.reset();
  CHECK(!held());
  return trace.str();
}

int main() {
  for (const auto& c : directed()) {
    std::printf("%s%s\n", c.name.c_str(), check(c, 0).c_str());
    for (int kind : {1, 2}) check(c, kind);
  }
  for (int kind = 0; kind < 3; ++kind)
    for (unsigned bits = 0; bits < 32; ++bits) {
      const auto native = rows(kind, false, bits & 8, bits & 16, bits),
                 rust = rows(kind, true, bits & 8, bits & 16, bits);
      if (native != rust) {
        std::fprintf(stderr, "partial page %u\nC++ %s\nRust%s\n", bits, native.c_str(), rust.c_str());
        return 1;
      }
      if (!kind) std::printf("partial page %u:%s\n", bits, native.c_str());
      for (unsigned char byte : native) traceDigest = (traceDigest ^ byte) * 1099511628211u;
      ++cases;
    }
  // Every single refusal in the paths that replace or read the image.
  for (Op op : {Show, Select, Leave, Save, Live, Capture, Message})
    for (unsigned at = 1; at < 12; ++at)
      for (unsigned length : {1u, 2u, 99u})
        for (int argument = 0; argument < 4; ++argument) {
          Script s;
          s.deny = at;
          s.denials = length;
          check({"refusal",
                 {{Show}, {op, argument, s}, {Live}, {Capture, 1}, {Prepare}, {Read}, {Leave}, {Read}, {Live}}},
                at % 3);
        }
  for (unsigned i = 0; i < 12000; ++i) {
    Case c;
    c.name = "random " + std::to_string(i);
    if (next() % 4) c.steps.push_back({Show});
    for (unsigned n = 3 + next() % 10; n; --n) {
      const auto op = Op(next() % 16);
      // Leave ends most of the walk, so keep it rare.
      if (op == Leave && next() % 3) continue;
      const int argument = op == Message ? int(next() % 2 * (next() % 100)) : op == Cover ? next() % 3 : next() % 4;
      c.steps.push_back({op, argument, next() % 2 ? Script{} : randomScript()});
    }
    check(c, i % 3);
  }
  std::printf("%u cases, trace %016llx\n", cases, static_cast<unsigned long long>(traceDigest));
}
#endif
