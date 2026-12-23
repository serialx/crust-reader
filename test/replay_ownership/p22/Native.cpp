// Drive the shipping dictionary publication and its Rust owner through equal scripts.
#include "World.h"

GfxRenderer renderer;
bool displaying() { return renderer.displayedSource(); }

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
  // The sizes of host owners say nothing about the C3. Bands and labels have the same size there.
  trace << " new";
  if (bytes >= 3000) trace << ' ' << bytes;
  if (fails(counts.deny, script.deny, script.denials)) {
    trace << " denied";
    return nullptr;
  }
  void* data = std::malloc(bytes);
  // No owner may rely on zeroed memory that the other language does not promise.
  memset(data, 0xa5, bytes);
  for (auto& block : blocks) {
    if (block.data) continue;
    block = {data, bytes};
    return data;
  }
  std::abort();
}
void* operator new[](size_t bytes, const std::nothrow_t& tag) noexcept { return operator new(bytes, tag); }
void operator delete(void* data) noexcept {
  for (auto& block : blocks) {
    if (!data || block.data != data) continue;
    block.data = nullptr;
    trace << " free";
    if (block.bytes >= 3000) trace << ' ' << block.bytes;
  }
  std::free(data);
}
void operator delete(void* data, size_t) noexcept { operator delete(data); }
void operator delete[](void* data) noexcept { operator delete(data); }
void operator delete[](void* data, size_t) noexcept { operator delete(data); }

#include "DictionaryPresentation.cpp"
#include "components/ResidentImageFrame.cpp"
#include "options.inc"

bool ListBandPresentation::prepareOption(const Popup& popup) {
  const bool live = popup.kind == Popup::Kind::Options;
  CHECK(live ? popup.options != nullptr : popup.saved != nullptr);
  const uint32_t drawn =
      live ? OptionPopup::draw(*popup.options, popup.value) : OptionPopup::draw(*popup.saved, popup.value);
  trace << (live ? " dialog-live #" : " dialog-saved #") << std::hex << drawn << std::dec << " over " << underlay
        << " hints " << script.hints << " turned " << orientation;
  // The plan of the page and the plan of the dialog share one budget.
  if (underlay > 24 * 1024 || fails(counts.dialog, script.dialog)) return false;
  plan = makeUniqueNoThrow<uint8_t[]>(64);
  // The hint labels come from the button map of the moment, also for a saved dialog.
  seed = hash(hash(drawn, script.hints), orientation);
  return plan != nullptr;
}

// A completed screen. It lends its page only while it lives.
struct Screen {
  const char* name;
  bool lookup, sampled;
  std::string page;  // empty: the screen has no page behind it
  bool alive = true;
};
struct DictionaryRows {
  const Screen* screen;
  uint32_t values, turned;
  bool page, repeat;
  std::unique_ptr<uint8_t[]> copy, strip;
  size_t length;
  uint32_t seed;
};

static XpAppText text(const std::string& value) {
  return {reinterpret_cast<const uint8_t*>(value.data()), value.size()};
}
static DictionaryRows* capture(const void* owner, const DictionarySample* sample, bool repeat, XpAppText* first) {
  const auto& screen = *static_cast<const Screen*>(owner);
  CHECK(sample && first && !first->data && !first->len);
  trace << " capture " << screen.name << ' ' << repeat << " '"
        << std::string_view(reinterpret_cast<const char*>(sample->message.data), sample->message.len) << "' "
        << sample->percent << sample->charging;
  // An expired page and a stale word cannot be described again.
  if (!screen.alive || fails(counts.capture, script.capture)) {
    trace << " expired";
    return nullptr;
  }
  uint32_t values = hash(sample->percent, sample->charging);
  for (size_t i = 0; i < sample->message.len; ++i) values = hash(values, sample->message.data[i]);
  for (char c : sample->clock) values = hash(values, uint8_t(c));
  std::unique_ptr<uint8_t[]> copy;
  if (repeat && !screen.page.empty()) {
    copy = makeUniqueNoThrow<uint8_t[]>(screen.page.size());
    if (!copy) return nullptr;
    memcpy(copy.get(), screen.page.data(), screen.page.size());
  }
  auto rows = makeUniqueNoThrow<DictionaryRows>();
  if (!rows) return nullptr;
  rows->screen = &screen;
  rows->values = values;
  rows->turned = orientation;
  rows->page = !screen.page.empty();
  rows->repeat = repeat;
  rows->copy = std::move(copy);
  rows->length = screen.page.size();
  if (rows->page) *first = text(screen.page);
  return rows.release();
}

extern "C" {
const uint8_t* xp_dictionary_rows_band(DictionaryRows* rows, int first, int count) {
  const int height = residentpanel::height();
  if (!rows->strip || first < 0 || first >= height || first % residentpanel::bandRows ||
      count != std::min(residentpanel::bandRows, height - first) || fails(counts.band, script.band)) {
    trace << " no-band@" << first;
    return nullptr;
  }
  // Each byte depends on its place on the panel, not on its place in the band.
  const int stride = residentpanel::stride();
  for (uint32_t i = 0, at = first * stride; i < uint32_t(count * stride); ++i, ++at)
    rows->strip[i] = rows->seed ^ at ^ at >> 8;
  return rows->strip.get();
}
void xp_dictionary_rows_drop(DictionaryRows* rows) {
  trace << " drop-page";
  delete rows;
}
bool xp_dictionary_rows_prepare(DictionaryRows* rows, const XpAppText* first) {
  trace << (first ? " prepare-first" : " prepare-again");
  if (rows->strip) return true;
  if (fails(counts.prepare, script.prepare)) return false;
  const uint8_t* bytes = nullptr;
  if (first) {
    CHECK(rows->screen->alive);
    bytes = first->data;
  } else {
    CHECK(rows->repeat);
    bytes = rows->copy.get();
  }
  CHECK((bytes != nullptr) == rows->page && (!first || first->len == rows->length));
  uint32_t seed = hash(rows->values, rows->turned);
  for (size_t i = 0; bytes && i < rows->length; ++i) seed = hash(seed, bytes[i]);
  rows->seed = seed;
  rows->strip = makeUniqueNoThrow<uint8_t[]>(residentpanel::bandBytes());
  return rows->strip != nullptr;
}
void xp_dictionary_rows_release_pixels(DictionaryRows* rows) {
  trace << " release-pixels";
  rows->strip.reset();
}
}

// Detached actions keep the page and ask it for each band.
namespace nested {
static DetachedRows& page(void* p) { return *static_cast<DetachedRows*>(p); }
static constexpr DetachedRows::Operations once{[](void* p, int first, int count) { return page(p).band(first, count); },
                                               [](void* p) { delete &page(p); }};
static constexpr DetachedRows::Operations twice{once.band, once.release, [](void* p) { return page(p).prepare(); },
                                                [](void* p) { CHECK(page(p).releasePixels()); }};
}  // namespace nested
static void refresh();
static void show(const char* what, PresentationRows& rows);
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
                                         if (fails(counts.action, script.action)) return false;
                                         auto next = self.labels;
                                         if (request.message) {
                                           if (next.messages[1]) return false;
                                           next.messages[next.messages[0] ? 1 : 0] = request.message;
                                         } else {
                                           if (!next.messages[0]) return false;
                                           next.progress[next.messages[1] ? 1 : 0] = request.progress;
                                         }
                                         show("action", *self.page);
                                         request.refresh(self.renderer);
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
static bool panel(const char* what, Band band) {
  std::vector<uint8_t> strip(residentpanel::stride() * residentpanel::bandRows);
  uint32_t sum = 0;
  trace << ' ' << what;
  const int last = residentpanel::lastBandStart(residentpanel::height());
  for (int at = 0; at <= last; at += residentpanel::bandRows) {
    const int first = residentpanel::forward() ? at : last - at;
    const int rows = std::min(residentpanel::bandRows, residentpanel::height() - first);
    std::fill(strip.begin(), strip.end(), 0x5a);
    if (!band(strip.data(), first, rows)) {
      trace << " refused@" << first;
      return false;
    }
    const auto end = strip.begin() + rows * residentpanel::stride();
    for (auto it = strip.begin(); it != end; ++it) sum = sum * 31 + *it;
    CHECK(std::all_of(end, strip.end(), [](uint8_t byte) { return byte == 0x5a; }));
  }
  trace << " #" << std::hex << sum << std::dec;
  return true;
}
static void show(const char* what, PresentationRows& rows) {
  CHECK(!rows.redrawScratch);
  panel(what, [&](uint8_t* out, int first, int count) { return rows.paintRows(out, first, count); });
}

// Every panel update forgets the displayed source, then reads the installed one.
static void refresh() {
  trace << " refresh";
  renderer.publishPresentation(nullptr);
  auto* s = display.source;
  if (!s) return;
  CHECK(s->struct_size >= sizeof(*s) && s->rows == residentpanel::bandRows && s->width == residentpanel::width());
  CHECK(s->capacity == uint32_t(residentpanel::bandBytes()));
  bool opened = false;
  panel("panel", [&](uint8_t* out, int first, int rows) {
    uint8_t* at = s->scratch;
    int y = first, count = rows;
    // Requests 1 to 4 spoil the first band, the others a later one.
    if (opened == (script.wild > 4)) switch (script.wild) {
        case 1:
        case 5:
          ++at;
          break;
        case 2:
        case 6:
          count = 0;
          break;
        case 3:
          y = 80, count = residentpanel::bandRows;
          break;
        case 4:
          count = 7;
          break;
        case 7:
          count = residentpanel::bandRows + 1;
          break;
        case 8:
          y = residentpanel::height() - 10;
          count = residentpanel::bandRows;
          break;
        case 9:
          y = 37, count = 3;
          break;
      }
    opened = true;
    if (s->paint(s->ctx, at, y, count) != XP_DISPLAY_OK) return false;
    memcpy(out, s->scratch, rows * residentpanel::stride());
    return true;
  });
}

extern "C" {
struct Parts {
  void* owner;
  const DetachedRows::Operations* operations;
};
void p22_publish(void* storage, const void* owner, CaptureDictionary, const DictionarySample*, bool lookup);
bool p22_submit(const void* selection, const void* definition, const OptionPopup*, int32_t selected);
void p22_forget_options(const void* definition, const OptionPopup*);
const OptionPopup* p22_state(void* storage, ReaderActionLabels* labels, int32_t* selection);
size_t p22_record_bytes();

void p22_geometry(size_t* out) {
  out[0] = residentpanel::width();
  out[1] = residentpanel::height();
  out[2] = residentpanel::stride();
  out[3] = residentpanel::first();
}
void p22_target(XpGlyphTarget* out) {
  XpPageTarget page;
  renderer.pageTarget(page, false);
  *out = page.glyphs;
}
bool p22_wrap(Parts* parts, const OptionPopup* popup, int32_t selection, bool repeat) {
  DetachedRows rows;
  rows.adopt(parts->owner, *parts->operations);
  if (!popup->wrapRows(rows, selection, repeat)) return false;
  rows.take(parts->owner, parts->operations);
  return true;
}
bool p22_actions(const PresentationSource* root, PresentationSource::Replay page, const ReaderActionLabels* labels,
                 ReaderActionPresentation::Remember remember, PresentationSource::Use use, void* context,
                 DetachedRows* out, bool repeat) {
  return ReaderActionPresentation::replay(renderer, *root, page, *labels, remember, use, context, out, repeat);
}
const PresentationSource* p22_presentation() { return renderer.presentationSource(); }
const PresentationSource* p22_displayed() { return renderer.displayedSource(); }
void p22_show(void* owner, PresentationSource::Replay replay) { renderer.publishPresentation(owner, replay); }
void p22_forget(const void* owner) { renderer.forgetDirectPresentation(owner); }
void p22_popup_geometry(const OptionPopup* popup) { popup->publishGeometry(); }
void p22_refresh() { refresh(); }
bool p22_inverted() { return display.isInverted(); }
bool p22_source(XpDisplaySource* source) { return display.setResidentTextSource(source); }
void p22_abandon() { display.abandonResidentText(); }
uint8_t* p22_allocate(size_t bytes) { return static_cast<uint8_t*>(operator new(bytes, std::nothrow)); }
void p22_free(uint8_t* data) { operator delete(data); }
void xp_native_splash_adopt(DetachedRows* out, void* owner, const DetachedRows::Operations* operations) {
  out->adopt(owner, *operations);
}
}

// One language at a time owns the records.
static bool rust;
static void publish(void* storage, const Screen& screen, const DictionarySample* sample) {
  (rust ? p22_publish : xp_native_dictionary_publish)(storage, &screen, capture, sample, screen.lookup);
}
// Native submission as ReaderOptionAccess::request makes it: the source lends only its popup call.
static bool submit(const void* selection, const void* definition, const OptionPopup& popup, int selected) {
  if (rust) return p22_submit(selection, definition, &popup, selected);
  const auto* source = dictionaryOptionSource(selection, definition);
  if (!source) return false;
  const Rect bounds{};
  struct Update {
    PopupRequest request;
    bool drawn = false;
  } update{{nullptr, bounds, selected, [](const GfxRenderer&) { refresh(); }, &popup}};
  source->withPresentationRows(
      [](void* p, PresentationRows& rows) {
        auto& update = *static_cast<Update*>(p);
        update.drawn = rows.popup && rows.popup(rows.owner, update.request);
      },
      &update);
  return update.drawn;
}
static const OptionPopup* state(void* storage, ReaderActionLabels* labels, int32_t* selection) {
  if (rust) return p22_state(storage, labels, selection);
  const auto& page = *static_cast<Publication*>(storage);
  *labels = page.labels;
  *selection = page.selection;
  return page.options;
}

// A popup or a settings list over the page, holding its source by address.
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
  Publish,  // argument is the screen
  Options,  // bit 0 the dialog, bit 1 without a definition, bit 2 only the definition, bit 3 a notice below
  Move,     // the highlight and the window of a dialog
  Edit,     // the labels of a dialog
  Retire,   // a closed dialog: bit 0 the dialog, bit 1 without a definition
  Forget,   // the screen of this storage draws again
  Expire,   // the model behind a screen goes away
  Rewrite,  // the page behind a screen changes
  Live,     // screenshot or popup visitor
  Capture,  // argument 1 repeats
  Prepare,  // of the capture
  Read,     // of the capture
  Release,  // pixels of the capture
  Drop,     // the capture
  Message,  // argument 0 text, else progress
  Cover,    // argument 0 puts an overlay on top, 1 removes it, 2 a navigation handoff
  Foreign,  // another screen publishes itself
  OpCount
};
static const char* const names[] = {"publish", "options", "move",    "edit",    "retire",  "forget",
                                    "expire",  "rewrite", "live",    "capture", "prepare", "read",
                                    "release", "drop",    "message", "cover",   "foreign"};
struct Step {
  Op op;
  int argument = 0;
  Script script{};
};
struct Case {
  std::string name;
  std::vector<Step> steps;
};
enum { Words, Definition, Lookup, Hidden, Footnote, Bare, ScreenCount };

// 0: X3 panel, 1: X4 from the top, 2: X4 from the bottom.
static void board(int kind) {
  using C = BoardConfig::DisplayController;
  BoardConfig::ACTIVE =
      kind ? BoardConfig::Board{800, 480, kind == 1 ? C::SSD1677 : C::UC8179} : BoardConfig::Board{792, 528, C::UC8253};
}

static std::string run(const Case& c, int kind, bool language) {
  trace.str("");
  rust = language;
  board(kind);
  {
    // The slots hold old commands until a page is complete.
    alignas(16) static uint8_t storage[ScreenCount][256];
    memset(storage, 0xc3, sizeof storage);
    CHECK(sizeof(Publication) <= sizeof storage[0] && p22_record_bytes() <= sizeof storage[0]);
    Screen screens[] = {{"words", false, false, "words page"},   {"definition", false, true, "entry"},
                        {"lookup", true, true, "book page"},     {"hidden", true, true, "book page"},
                        {"footnote", false, false, "note page"}, {"bare", true, true, ""}};
    OptionPopup popups[] = {OptionPopup{"error"}, OptionPopup{"long"}};
    popups[0].title = "Selection";
    popups[0].options = {"Back"};
    popups[1].headline = "Book";
    popups[1].message = "Choose";
    for (int i = 0; i < 20; ++i) popups[1].options.push_back("row" + std::to_string(i));
    const std::string notice = "Looking up";
    int last = -1;
    std::unique_ptr<DetachedRows> held;
    play({});
    for (const auto& step : c.steps) {
      play(step.script);
      const auto turned = orientation;
      trace << "\n   " << names[step.op] << ' ' << step.argument << ':';
      const auto* source = renderer.displayedSource();
      switch (step.op) {
        case Publish: {
          // A closed screen cannot draw, so a new one takes its place.
          auto& screen = screens[step.argument];
          screen.alive = true;
          DictionarySample sample{{nullptr, 0}, 73, true, "12:34"};
          if (step.argument != Hidden) sample.message = text(notice);
          publish(storage[step.argument], screen, screen.sampled ? &sample : nullptr);
          memset(static_cast<void*>(&sample), 0xee, sizeof sample);
          last = step.argument;
          break;
        }
        case Options: {
          const auto& popup = popups[step.argument & 1];
          trace << (submit(step.argument & 4 ? nullptr : storage[Words],
                           step.argument & 2   ? nullptr
                           : step.argument & 8 ? storage[Lookup]
                                               : storage[Definition],
                           popup, popup.selected)
                        ? " drawn"
                        : " kept");
          break;
        }
        case Move: {
          auto& popup = popups[step.argument & 1];
          popup.selected = (popup.selected + 7) % popup.options.size();
          popup.firstOption = std::min<int>(popup.selected, popup.options.size() - 1);
          break;
        }
        case Edit:
          popups[step.argument & 1].options[0] += '!';
          break;
        case Retire: {
          const void* parent = step.argument & 2 ? nullptr : storage[Definition];
          const auto& popup = popups[step.argument & 1];
          rust ? p22_forget_options(parent, &popup) : forgetDictionaryOptions(parent, popup);
          break;
        }
        case Forget:
          renderer.forgetDirectPresentation(storage[step.argument]);
          break;
        case Expire:
          screens[step.argument].alive = false;
          break;
        case Rewrite:
          if (!screens[step.argument].page.empty()) screens[step.argument].page += '+';
          break;
        case Live:
          if (source)
            trace << (source->withPresentationRows([](void*, PresentationRows& rows) { show("rows", rows); }, nullptr)
                          ? " lent"
                          : " refused");
          break;
        case Capture:
          if (!held) held = std::make_unique<DetachedRows>();
          held->allowChangedSource = step.script.hints & 1;
          if (source) trace << (source->captureDetachedRows(*held, step.argument) ? " captured" : " refused");
          CHECK(held->allowChangedSource == (step.script.hints & 1));
          trace << (*held ? " held" : " empty") << (held->canReleasePixels() ? " repeat" : "")
                << (held->allBandsPrepared() ? " all" : "") << ' ' << held->planBytes()
                << (held->redrawScratch() ? " scratch" : "");
          break;
        case Prepare:
          if (held) trace << (held->prepare() ? " ready" : " refused") << (*held ? "" : " empty");
          break;
        case Read:
          // Consumers read the bands only after a successful preparation.
          if (held && *held && held->prepare())
            panel("bands", [&](uint8_t* out, int first, int count) {
              const auto* data = held->band(first, count);
              if (data) memcpy(out, data, count * residentpanel::stride());
              return data != nullptr;
            });
          break;
        case Release:
          if (held) trace << (held->releasePixels() ? " released" : " kept");
          break;
        case Drop:
          held.reset();
          break;
        case Message: {
          const auto* top = renderer.presentationSource();
          const Rect bounds{};
          struct Update {
            PopupRequest request;
            bool drawn = false;
          } update{{step.argument ? nullptr : "Note", bounds, step.argument, [](const GfxRenderer&) { refresh(); }}};
          if (top)
            top->withPresentationRows(
                [](void* p, PresentationRows& rows) {
                  auto& update = *static_cast<Update*>(p);
                  update.drawn = rows.popup && rows.popup(rows.owner, update.request);
                },
                &update);
          trace << (update.drawn ? " drawn" : " transient");
          break;
        }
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
        case OpCount:
          break;
      }
      // Who is displayed, and what its record says after a success or a rollback.
      trace << " -> ";
      const auto* now = renderer.displayedSource();
      if (now && OwnedPresentation::from(now)) {
        trace << "overlay over ";
        now = OwnedPresentation::from(now)->root();
      }
      int owner = -1;
      for (int i = 0; now && i < ScreenCount; ++i)
        if (now->owner == storage[i]) owner = i;
      trace << (!now ? "none" : owner >= 0 ? screens[owner].name : now->owner == &foreign ? "foreign" : "other");
      if (renderer.navigationOrigin()) trace << " origin";
      if (last >= 0) {
        ReaderActionLabels labels;
        int32_t selection;
        const auto* popup = state(storage[last], &labels, &selection);
        trace << " [" << (popup ? popup->name : "-") << ' ' << selection << ' '
              << (labels.messages[0] ? labels.messages[0] : "-") << ' ' << int(labels.progress[0]) << ' '
              << (labels.messages[1] ? labels.messages[1] : "-") << ' ' << int(labels.progress[1]) << ']';
      }
      CHECK(!display.source && orientation == turned);
    }
    play({});
    trace << "\n   end:";
    renderer.publishPresentation(&foreign, foreignReplay);
    renderer.publishPresentation(nullptr);
    held.reset();
  }
  if (held()) {
    std::fprintf(stderr, "%s: %u blocks leaked\n%s\n", c.name.c_str(), held(), trace.str().c_str());
    std::exit(1);
  }
  return trace.str();
}

static uint64_t digest = 14695981039346656037u;
static unsigned cases;
// How often the generated part reached each outcome, so that a weaker generator is visible.
static const char* const outcomes[] = {" drawn",      " kept",    " captured",     " refused",
                                       " denied",     " expired", " lent",         " abandon",
                                       " no-install", " no-band", " dialog-saved", " prepare-again"};
static unsigned reached[std::size(outcomes)];
static std::string check(const Case& c, int kind) {
  const auto native = run(c, kind, false), owned = run(c, kind, true);
  if (native != owned) {
    std::fprintf(stderr, "%s on board %d\nC++ %s\nRust%s\n", c.name.c_str(), kind, native.c_str(), owned.c_str());
    std::exit(1);
  }
  for (unsigned char byte : native) digest = (digest ^ byte) * 1099511628211u;
  for (size_t i = 0; i < std::size(outcomes); ++i) reached[i] += native.find(outcomes[i]) != std::string::npos;
  ++cases;
  return native;
}

template <class Change>
static Script with(Change change) {
  Script s;
  change(s);
  return s;
}

static std::vector<Case> directed() {
  const auto denied = [](unsigned at, unsigned length = 1) {
    return with([=](Script& s) { s.deny = at, s.denials = length; });
  };
  const Script turned = with([](Script& s) { s.orientation = 3; });
  const Script remapped = with([](Script& s) { s.hints = 2; });
  const Script inverted = with([](Script& s) { s.inverted = true; });
  const Script expired = with([](Script& s) { s.capture = 1; });
  const Script raster = with([](Script& s) { s.prepare = 1; });
  const Script generation = with([](Script& s) { s.dialog = 1; });
  const Script install = with([](Script& s) { s.install = 1; });
  const Script strip = with([](Script& s) { s.strip = 1; });
  std::vector<Case> list;
  for (int screen = 0; screen < ScreenCount; ++screen)
    list.push_back({"screen " + std::to_string(screen) + ": visitor, one capture, repeat capture",
                    {{Publish, screen},
                     {Live},
                     {Capture},
                     {Prepare},
                     {Read},
                     {Release},
                     {Drop},
                     {Capture, 1},
                     {Release},
                     {Expire, screen},
                     {Live},
                     {Prepare},
                     {Read}}});
  const std::vector<Case> rest{
      {"dialog over words: visitor, captures, close",
       {{Publish, Words}, {Options}, {Live}, {Capture}, {Read}, {Capture, 1}, {Release}, {Read}, {Retire}, {Forget}}},
      {"dialog over a definition: the definition forgets it",
       {{Publish, Definition}, {Options}, {Live}, {Retire, 1}, {Live}, {Retire}, {Live}}},
      {"dialog without a definition below", {{Publish, Words}, {Options, 2}, {Live}, {Retire, 2}, {Live}}},
      {"dialog: the page is captured once and never wrapped twice",
       {{Publish, Words}, {Options, 1}, {Move, 1}, {Options, 1}, {Options}, {Live}, {Options, 1}, {Live}}},
      {"dialog: saved labels survive the widget",
       {{Publish, Words}, {Move, 1}, {Options, 1}, {Capture, 1}, {Release}, {Edit, 1}, {Move, 1}, {Read}, {Live}}},
      {"dialog: a moved highlight is not displayed before its update",
       {{Publish, Words}, {Options, 1}, {Move, 1}, {Live}, {Capture, 1}, {Options, 1}, {Live}}},
      {"dialog: hints changed between display and replay",
       {{Publish, Words}, {Options}, {Live, 0, remapped}, {Capture, 1, remapped}, {Release}, {Prepare}, {Read}}},
      {"dialog: turned screen", {{Publish, Words}, {Options, 0, turned}, {Capture, 1, turned}, {Release}, {Read}}},
      {"dialog: inverted panel", {{Publish, Words}, {Options, 0, inverted}, {Live, 0, inverted}}},
      {"dialog: owner is another screen",
       {{Options}, {Publish, Lookup}, {Options}, {Publish, Footnote}, {Options}, {Foreign}, {Options}}},
      {"dialog: only the definition may supply the page",
       {{Publish, Words}, {Options, 4}, {Options, 6}, {Publish, Definition}, {Options, 6}, {Options, 4}}},
      {"dialog: not over an overlay",
       {{Publish, Words}, {Cover}, {Options}, {Live}, {Cover, 1}, {Options}, {Cover}, {Retire}, {Live}}},
      {"dialog: after a navigation handoff",
       {{Publish, Words}, {Cover, 2}, {Options}, {Publish, Words}, {Options}, {Live}}},
      {"dialog: retired under an overlay", {{Publish, Definition}, {Options}, {Cover}, {Retire}, {Live}, {Cover, 1}}},
      {"rollback: expired page, then a good one",
       {{Publish, Words}, {Options, 0, expired}, {Live}, {Options}, {Options, 1, expired}, {Live}}},
      {"rollback: page raster", {{Publish, Words}, {Options, 0, raster}, {Options}, {Options, 1, raster}, {Live}}},
      {"rollback: changed font generation",
       {{Publish, Words}, {Options}, {Options, 1, generation}, {Live}, {Live, 0, generation}}},
      {"rollback: display source", {{Publish, Words}, {Options}, {Options, 1, install}, {Live}, {Options, 1}}},
      {"rollback: messages own the page",
       {{Publish, Lookup}, {Options, 8}, {Live}, {Options, 9}, {Publish, Lookup}, {Message}, {Options, 8}, {Live}}},
      {"rollback: strip under the recorded dialog",
       {{Publish, Words}, {Options, 0, with([](Script& s) { s.strip = 2; })}, {Live}}},
      {"rollback: renderer draws into a strip",
       {{Publish, Words}, {Options, 0, strip}, {Options}, {Options, 1, strip}}},
      {"rollback: no memory at all", {{Publish, Words}, {Options}, {Options, 1, denied(1, 99)}, {Live}, {Capture, 1}}},
      {"rollback: closed model", {{Publish, Words}, {Options}, {Expire, Words}, {Options, 1}, {Live}, {Capture, 1}}},
      {"changed page", {{Publish, Definition}, {Capture, 1}, {Rewrite, Definition}, {Live}, {Release}, {Read}}},
      {"capture: a refused one keeps the held rows",
       {{Publish, Words}, {Capture, 1}, {Capture, 1, denied(1)}, {Read}, {Capture, 0, expired}, {Read}, {Capture}}},
      {"capture: refused second preparation",
       {{Publish, Words}, {Options}, {Capture, 1}, {Release}, {Prepare, 0, denied(1)}, {Prepare}, {Read}}},
      {"messages: both, with progress",
       {{Publish, Lookup},
        {Message, 5},
        {Message},
        {Message, 40},
        {Message},
        {Message, 60},
        {Message},
        {Live},
        {Capture},
        {Read},
        {Capture, 1},
        {Release},
        {Expire, Lookup},
        {Read}}},
      {"messages: refused", {{Publish, Lookup}, {Message, 0, with([](Script& s) { s.action = 1; })}, {Live}}},
      {"messages: expired page", {{Publish, Lookup}, {Message}, {Message, 0, expired}, {Live}, {Capture, 1, expired}}},
      {"messages: only the notice takes them",
       {{Publish, Words}, {Message}, {Publish, Definition}, {Message}, {Publish, Footnote}, {Message}}},
      {"messages: under an overlay", {{Publish, Lookup}, {Cover}, {Message}, {Live}}},
      {"messages: a new notice starts without them", {{Publish, Lookup}, {Message}, {Publish, Lookup}, {Live}}},
      {"stale: forgotten storage",
       {{Publish, Words}, {Forget, Definition}, {Live}, {Forget, Words}, {Live}, {Capture}, {Options}}},
  };
  list.insert(list.end(), rest.begin(), rest.end());
  for (unsigned at = 1; at <= 9; ++at)
    list.push_back({"interrupted: band request " + std::to_string(at),
                    {{Publish, Words}, {Options, 0, with([=](Script& s) { s.wild = at; })}, {Live}, {Options, 1}}});
  for (unsigned at = 1; at <= 4; ++at)
    list.push_back({"interrupted: page band " + std::to_string(at),
                    {{Publish, Words}, {Options, 0, with([=](Script& s) { s.band = at; })}, {Live}}});
  return list;
}

static uint32_t next() {
  static uint32_t state = 0x2222;
  state ^= state << 13;
  state ^= state >> 17;
  state ^= state << 5;
  return state;
}
static Script randomScript() {
  Script s;
  const auto rare = [](uint32_t range) { return next() % 5 ? 0 : 1 + next() % range; };
  s.deny = rare(9);
  s.denials = 1 + next() % 3 * (next() % 4);
  s.capture = rare(2);
  s.prepare = rare(2);
  s.band = rare(9);
  s.dialog = rare(2);
  s.action = rare(2);
  s.install = rare(2);
  s.wild = rare(9);
  s.strip = rare(3);
  s.orientation = rare(3);
  s.hints = rare(3);
  s.inverted = next() % 4 == 0;
  return s;
}

int main() {
  for (const auto& c : directed()) {
    std::printf("%s%s\n", c.name.c_str(), check(c, 0).c_str());
    for (int kind : {1, 2}) check(c, kind);
  }
  // Every single refusal in the paths that replay a page, from each state it can be in.
  const std::vector<std::vector<Step>> states{{{Publish, Words}},
                                              {{Publish, Words}, {Options}},
                                              {{Publish, Definition}, {Options, 1}},
                                              {{Publish, Lookup}},
                                              {{Publish, Lookup}, {Message}},
                                              {{Publish, Footnote}},
                                              {{Publish, Bare}, {Message}},
                                              {{Publish, Words}, {Capture, 1}, {Release}}};
  for (const auto& state : states)
    for (Op op : {Options, Live, Capture, Prepare, Message})
      for (int argument = 0; argument < 2; ++argument)
        for (unsigned at = 1; at < 12; ++at)
          for (unsigned length : {1u, 2u, 99u}) {
            Case c{"refusal", state};
            c.steps.push_back({op, argument, with([=](Script& s) { s.deny = at, s.denials = length; })});
            c.steps.insert(c.steps.end(), {{Live}, {Capture, 1}, {Read}, {Options, 1}, {Live}});
            check(c, at % 3);
          }
  for (unsigned i = 0; i < 12000; ++i) {
    Case c;
    c.name = "random " + std::to_string(i);
    const int main = next() % ScreenCount;
    // Half of the walks start from a dialog over a page that may supply it.
    if (next() % 2) {
      c.steps = {{Publish, int(next() % 2)}, {Options, int(next() % 2)}};
      if (next() % 2) c.steps.insert(c.steps.end(), {{Capture, 1}, {Release, 0}});
    }
    for (unsigned n = 3 + next() % 12; n; --n) {
      auto op = Op(next() % OpCount);
      if (c.steps.empty() && next() % 8) op = Publish;
      // These end most of a walk, so keep them rare.
      if ((op == Foreign || op == Forget || op == Expire || op == Publish) && !c.steps.empty() && next() % 3)
        op = next() % 2 ? Options : Capture;
      const int argument = op == Message                               ? int(next() % 2 * (next() % 100))
                           : op == Cover                               ? int(next() % 3)
                           : op == Options                             ? int(next() % 16)
                           : op == Move || op == Edit || op == Capture ? int(next() % 2)
                           : op == Retire                              ? int(next() % 4)
                           : op == Publish || op == Forget || op == Expire || op == Rewrite
                               ? (next() % 3 ? main : int(next() % ScreenCount))
                               : 0;
      c.steps.push_back({op, argument, next() % 3 ? Script{} : randomScript()});
    }
    check(c, i % 3);
  }
  std::printf("outcomes:");
  for (size_t i = 0; i < std::size(outcomes); ++i) std::printf("%s%s %u", i ? "," : "", outcomes[i], reached[i]);
  std::printf("\n%u cases, trace %016llx\n", cases, static_cast<unsigned long long>(digest));
}
