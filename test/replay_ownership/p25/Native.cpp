// Run the Rust dialog record and its shipping native services through a scripted world, with the
// real list copier and the real capture of a suspended settings list.
#include <xp_simple_screen.h>

#include <cstdio>
#include <functional>
#include <map>
#include <new>
#include <random>
#include <vector>

#include "fixture.inc"

#define LOG_INF(tag, format, name, bands) note(name, bands)

static std::string trace;
extern "C" void note(const char* name, int value) {
  trace += ' ';
  trace += name;
  trace += ' ';
  trace += std::to_string(value);
}
static void word(const char* name) {
  trace += ' ';
  trace += name;
}

struct Labels {
  const char *btn1, *btn2, *btn3, *btn4;
};
struct MappedInputManager {
  using Labels = ::Labels;
  Labels mapLabels(const char* a, const char* b, const char* c, const char* d) const {
    word("map");
    for (auto* s : {a, b, c, d}) word(s ? s : "-");
    return {c, d, a, b};
  }
  Labels mapDirectionalLabels(const char* a, const char* b, const char* left, const char* right, const char* up,
                              const char* down) const {
    word("directions");
    for (auto* s : {a, b, left, right, up, down}) word(s ? s : "-");
    return {up, down, a, b};
  }
} static mappedInputManager;
static void drawReaderUtilityFooter(GfxRenderer&, const MappedInputManager&, XpUiRect clip, const XpAppText* labels) {
  note("footer", clip.x);
  for (unsigned i = 0; i < 4; ++i)
    trace += " " + std::string(reinterpret_cast<const char*>(labels[i].data), labels[i].len);
}
struct QrUtils {
  static bool freeze(ListBandPresentation&, GfxRenderer&, const uint8_t*, size_t, const XpUiCommand&, XpUiRect) {
    abort();
  }
};
struct {
  bool band = true;
  bool usesBandPath() const { return band; }
} static display;
static const char* tr(int) { return "Delete?"; }
constexpr int SMALL_FONT_ID = 1;
enum { STR_DELETE_ITEM_CONFIRM, STR_SET_SLEEP_COVER_CONFIRM };

// The origin rebuilds natively in both versions. Only its creation is under test.
struct NavigationList {
  GfxRenderer& renderer;
  ListBandPresentation::Receipt receipt;
  PresentationSource source{};
  struct Kind {
    bool (*rebuild)(NavigationList&, DetachedRows&);
    void (*destroy)(NavigationList*);
  };
  struct Destroy {
    void operator()(NavigationList* kept) const { kept->kind.destroy(kept); }
  };
  template <class Origin>
  static void destroy(NavigationList* kept) {
    delete static_cast<Origin*>(kept);
  }
  template <class Origin>
  static constexpr Kind kindOf(bool (*rebuild)(NavigationList&, DetachedRows&)) {
    return {rebuild, destroy<Origin>};
  }
  const Kind& kind;
  static std::unique_ptr<NavigationList, Destroy> origin;
  NavigationList(const Kind& kind, GfxRenderer& r, const ListBandPresentation::Receipt& shown)
      : renderer(r), receipt(shown), kind(kind) {
    note("origin commands", shown.commands);
    note("battery", shown.status.battery);
  }
  static void* operator new(size_t size, const std::nothrow_t&) noexcept { return permit() ? malloc(size) : nullptr; }
  static void operator delete(void* p) { free(p); }
  static void operator delete(void* p, const std::nothrow_t&) { free(p); }
  static void handoff(GfxRenderer& r, NavigationList* next) {
    note("handoff", next != nullptr);
    origin.reset(next);
    r.publishPresentation(next ? &next->source : nullptr);
    DetachedRows rows;
    if (next) next->kind.rebuild(*next, rows);
  }
};
std::unique_ptr<NavigationList, NavigationList::Destroy> NavigationList::origin;
static std::unique_ptr<ListBandPresentation> prepareConfirmationFrame(GfxRenderer&, const MappedInputManager&,
                                                                      const char* heading, const char* body,
                                                                      uint8_t selection) {
  note(heading, selection);
  word(body);
  // The delete origin stops here. The viewer owns the pointer it receives.
  static const XpUiScene scene{};
  return permit() ? std::make_unique<ListBandPresentation>(renderer, scene) : nullptr;
}

// A suspended list as RustActivityAdapter stores it, with the receipt in the command tail.
struct XpPaintedList {
  XpUiCommand* commands;
  unsigned capacity;
};
constexpr unsigned slots = 4;
static_assert(sizeof(ListBandPresentation::Receipt) == 9 * sizeof(uint64_t));
static_assert(sizeof(ListBandPresentation::Receipt) <= slots * sizeof(XpUiCommand));
static bool describePaintedRow(void*, const XpUiCommand& c, SleepListLeaf& leaf) {
  note("parent row", c.resource);
  leaf.labels[0] = "Settings row";
  return scenario != "parent-row";
}
struct RustActivityAdapter {
  static bool captureDialogUnderlay(const PresentationSource*, DetachedRows&);
};
// Stands in for the EPUB page replay: a strip that can be released, or a one-shot page.
static bool captureRestoredPercentPage(const void* reader, DetachedRows& rows, bool repeat) {
  note("page", repeat);
  if (!reader || scenario == "page-refused" || !permit()) return false;
  static constexpr DetachedRows::Operations repeated{[](void*, int, int) -> const uint8_t* { abort(); },
                                                     [](void*) { word("drop-page"); },
                                                     [](void*) {
                                                       word("prepare-page");
                                                       return scenario != "page-lost";
                                                     },
                                                     [](void*) { word("release-page"); }};
  static constexpr DetachedRows::Operations once{repeated.band, repeated.release};
  rows.adopt(nullptr, repeat && scenario != "page-once" ? repeated : once);
  return true;
}

// Host pointers make the record larger. device.rs checks the C3 record against the real layout.
struct HostLayout {
  void* words[24];
};
#include "native.inc"

static std::string labelText;
static bool labelsMissing;
extern "C" const char* p25_label(uint8_t kind, const void* owner, const void* parent, uint32_t handle) {
  static constexpr const char* kinds[] = {"confirmation", "interval", "percent"};
  static std::map<uint32_t, std::string> strings;
  note(kinds[kind], handle);
  CHECK(owner);
  word(!parent ? "alone" : "over");
  if (labelsMissing || handle == 99) return nullptr;
  if (handle == 1003) return ROM;
  return (strings[handle] = labelText + std::to_string(handle)).c_str();
}
extern "C" {
void* p25_bands(bool percent, const XpUiCommand* commands, uint16_t count, DialogBinding* args) {
  const XpUiScene scene{commands, nullptr, nullptr, 1, count, 0, 0, XP_UI_NONE, 0};
  return prepare(percent ? XP_SIMPLE_PERCENT : XP_SIMPLE_DIALOG, &scene, args);
}
bool p25_current(const void* slot) { return renderer.presentationSource() == slot; }
// What the retired C++ code kept. p32 checks the Rust owner that replaced it.
struct DeleteQuestion final : NavigationList {
  std::unique_ptr<char[]> title;
  uint8_t selection;
  DeleteQuestion(const ListBandPresentation::Receipt& shown, uint8_t selection, std::unique_ptr<char[]> title)
      : NavigationList(KIND, ::renderer, shown), title(std::move(title)), selection(selection) {}
  static bool rebuild(NavigationList& kept, DetachedRows& rows) {
    auto& self = static_cast<DeleteQuestion&>(kept);
    return xp_native_dialog_begin(&self.receipt, tr(STR_DELETE_ITEM_CONFIRM), self.title.get(), self.selection, &rows);
  }
  static constexpr Kind KIND = kindOf<DeleteQuestion>(rebuild);
};
void p25_keep(void* slot, const char* body, uint8_t selection) {
  CHECK(body && selection <= 1 && renderer.presentationSource() == slot);
  const size_t length = strlen(body) + 1;
  if (auto copy = makeUniqueNoThrow<char[]>(length)) {
    memcpy(copy.get(), body, length);
    NavigationList::handoff(
        renderer, new (std::nothrow) DeleteQuestion(*static_cast<const ListBandPresentation::Receipt*>(slot), selection,
                                                    std::move(copy)));
    renderer.forgetPresentation(static_cast<const PresentationSource*>(slot));
  }
}
const void* p25_retire(void* slot) { return xp_native_dialog_begin(slot, nullptr, nullptr, 0, nullptr); }
bool p25_replay(void*, PresentationSource::Use, void*, DetachedRows*, bool);
void* p25_present(void* layout, const XpUiCommand*, uint16_t count, uint8_t kind, void* owner, const void* parent);
const void* p25_begin(void* layout, bool erase, int retiring);
}

struct Case {
  std::string name, steps;
  uint8_t kind = 0;
  bool erase = false, suspended = false;
  std::vector<std::pair<int, uint32_t>> commands;
  std::string fault;  // active from the step marked '!'
  bool operands = true, reader = true;
};

struct Session {
  const Case& test;
  alignas(16) uint8_t layout[sizeof(HostLayout)];
  std::vector<XpUiCommand> commands;
  XpUiCommand listCommands[2 + slots]{};
  XpPaintedList list{listCommands, 2 + slots};
  const PresentationSource* listSource;
  int owner = 0, page = 0;
  PresentationSource saved{}, other{};
  const void* parent = nullptr;
  SimpleBands* frame = nullptr;
  bool intact = false;
  DetachedRows rows;

  static void visit(void* p, PresentationRows& rows) {
    auto& self = *static_cast<Session*>(p);
    uint8_t byte[1024]{};
    word("visit");
    CHECK(rows.redrawScratch == strip && rows.paintRows(byte, 7, 1) && byte[0] == 73);
    // The source stays current while its rows are lent.
    CHECK(renderer.presentationSource() == self.current());
  }
  const PresentationSource* current() const { return reinterpret_cast<const PresentationSource*>(layout); }

  explicit Session(const Case& c) : test(c) {
    memset(layout, 0xa5, sizeof(layout));
    commands.reserve(16);  // an empty scene still has an address
    for (auto [kind, resource] : c.commands) {
      XpUiCommand command{};
      command.rect = {4, 0, 9, 9};
      command.kind = kind;
      command.resource = resource;
      command.generation = 1;
      command.paint = resource % 2;
      commands.push_back(command);
    }
    listCommands[0].kind = XP_UI_CLEAR;
    listCommands[1].kind = XP_UI_TEXT_HANDLE;
    listCommands[1].generation = listCommands[1].resource = 1;
    using Receipt = ListBandPresentation::Receipt;
    auto* receipt = new (listCommands + 2) Receipt{};
    receipt->source = {&list, nullptr};
    receipt->commands = 2;
    listSource = &receipt->source;
    renderer = {};
    renderer.current = c.suspended ? listSource : nullptr;
    display.band = true;
    labelText = "label";
    labelsMissing = false;
    scenario.clear();
  }
  ~Session() {
    release();
    rows.reset();
    renderer.current = nullptr;
    NavigationList::origin.reset();
  }

  const void* begin(int retiring) {
    const auto* source = p25_begin(layout, test.erase, retiring);
    intact = false;
    note("begin", source == listSource ? 1 : source == &other ? 2 : source ? 3 : 0);
    return source;
  }
  void paint() {
    if (test.kind == 2) {
      // Percent forgets the command source at its layout and always names its reader.
      if (renderer.presentationSource() == current()) renderer.forgetPresentation(current());
      intact = false;
      parent = test.reader ? &page : nullptr;
    } else {
      const auto* source = begin(-1);
      // settings::painted::recorded::parent admits only a recorded list.
      parent = !commands.empty() && commands[0].kind != XP_UI_CLEAR && source == listSource ? source : nullptr;
    }
    memset(layout, 0x5a, sizeof(layout));
    const XpUiScene scene{commands.data(), nullptr, nullptr, 1, uint16_t(commands.size()), 0, 0, XP_UI_NONE, 0};
    frame = static_cast<SimpleBands*>(
        test.operands ? p25_present(layout, commands.data(), commands.size(), test.kind, &owner, parent)
                      : prepare(XP_SIMPLE_DIALOG, &scene, nullptr));
    note("painted", frame != nullptr);
  }
  void release() {
    if (!frame) return;
    releaseFrame(frame);
    frame = nullptr;
    if (renderer.presentationSource() == current()) {
      saved = *current();
      CHECK(saved.owner == layout && saved.replay);
      intact = true;
    }
  }
  void capture(bool repeat) {
    if (!intact) return word("none");
    const bool ok = saved.captureDetachedRows(rows, repeat);
    note("captured", ok);
    note("repeatable", rows.canReleasePixels());
    if (rows) note("bytes", rows.planBytes());
  }
  void step(char op) {
    auto& receipt = *reinterpret_cast<ListBandPresentation::Receipt*>(layout);
    switch (op) {
      case 'r':
        release();
        paint();
        release();
        break;
      case 'w':  // leave the frame installed
        release();
        paint();
        break;
      case 'e':
        release();
        break;
      case 'v':
        if (!intact) return word("none");
        note("visited", saved.withPresentationRows(visit, this));
        break;
      case 'c':
        capture(false);
        break;
      case 'C':
        capture(true);
        break;
      case 'p':
        if (rows) note("released", rows.releasePixels());
        if (rows) note("prepared", rows.prepare());
        note("rows", bool(rows));
        break;
      case 'b':
        if (rows) note("band", *rows.band(7, 1));
        break;
      case 'd':
        rows.reset();
        break;
      case 's':
        renderer.current = &other;
        break;
      case 'k':
        if (intact) renderer.current = current();
        break;
      case 'a':
        renderer.angle = 1 + renderer.angle % 4;
        break;
      case 'l':
        labelText = labelText == "label" ? "changed" : "label";
        break;
      case 'm':
        if (intact) receipt.popups[0] = {{"Wait"}, 40, ListBandPresentation::Popup::Kind::Message};
        break;
      case 'o': {
        static const OptionPopup popup{"Options"};
        if (intact) receipt.popups[1] = {{.options = &popup}, 2, ListBandPresentation::Popup::Kind::Options};
        break;
      }
      case 'g':
        if (intact) receipt.popups[1] = {{"Copy"}, 60, ListBandPresentation::Popup::Kind::Progress};
        break;
      case '!':
        scenario = test.fault;
        labelsMissing = test.fault == "labels";
        display.band = test.fault != "buffered";
        break;
      case '.':
        scenario.clear();
        labelsMissing = false;
        display.band = true;
        break;
      case 'x':  // cancel
      case 'y':  // confirm
      case 'z':  // exit without a painted row
        release();
        if (test.kind == 2) {
          if (renderer.presentationSource() == current()) renderer.forgetPresentation(current());
          intact = false;
        } else {
          begin(op - 'x');
        }
        // The owner is gone. Only copied rows may be used after this step.
        memset(layout, 0x77, sizeof(layout));
        memset(commands.data(), 0x77, commands.size() * sizeof(XpUiCommand));
        break;
      default:
        CHECK(false);
    }
  }
  std::vector<int> run(int deniedStep, int deniedAllocation) {
    std::vector<int> allocations;
    int index = 0;
    for (char op : test.steps) {
      builds = attempts = 0;
      deny = index == deniedStep ? deniedAllocation : 0;
      trace += std::string("\n    ") + op + ":";
      step(op);
      const auto* source = renderer.presentationSource();
      const char* where = !source                  ? "nothing"
                          : source == current()    ? "dialog"
                          : source == listSource   ? "list"
                          : source == &other       ? "other"
                          : NavigationList::origin ? "origin"
                                                   : "lost";
      trace += std::string(" = ") + where;
      CHECK(renderer.clip[0] == 0);
      allocations.push_back(attempts);
      ++index;
    }
    deny = 0;
    return allocations;
  }
};

static std::string run(const Case& test, int step, int allocation, std::vector<int>& counts) {
  trace.clear();
  {
    Session session(test);
    counts = session.run(step, allocation);
    trace += "\n    end:";
  }
  return trace;
}
static unsigned cases;
// FNV-1a over every trace. native.golden keeps the value of the retired C++ presentation.
static uint64_t digest = 0xcbf29ce484222325;
static std::map<std::string, unsigned> outcomes;
static std::vector<int> check(const Case& test, int step = -1, int allocation = 0, std::string* out = nullptr) {
  std::vector<int> counts;
  const auto result = run(test, step, allocation, counts);
  ++cases;
  for (const uint8_t byte : result) digest = (digest ^ byte) * 0x100000001b3;
  // An agreement between two refusals proves little. Count what the generated cases reached.
  for (const char* outcome :
       {"painted 0",    "painted 1",  "visited 0",  "visited 1", "captured 0", "captured 1", "repeatable 0",
        "repeatable 1", "prepared 0", "prepared 1", "handoff 0", "handoff 1",  "underlay 0", "icon 28",
        "directions",   "footer 2",   "= dialog",   "= list",    "= other",    "= origin",   "= lost"})
    for (size_t at = 0; (at = result.find(outcome, at)) != std::string::npos; ++at) ++outcomes[outcome];
  if (out) *out = result;
  return counts;
}
// Refuse each allocation of each step, then let the remaining steps recover.
static void sweep(const Case& test) {
  const auto counts = check(test);
  for (unsigned step = 0; step < counts.size(); ++step)
    for (int n = 1; n <= counts[step]; ++n) check(test, step, n);
}

using Commands = std::vector<std::pair<int, uint32_t>>;
static const Commands confirmation{{XP_UI_CLEAR, 0},    {XP_UI_TEXT_HANDLE, 1}, {XP_UI_TEXT_HANDLE, 2},
                                   {XP_UI_FILL, 0},     {XP_UI_TEXT_HANDLE, 3}, {XP_UI_TEXT_HANDLE, 4},
                                   {XP_UI_BITMAP, 1001}};
static const Commands interval{{XP_UI_FILL, 0}, {XP_UI_TEXT_HANDLE, 1}, {XP_UI_TEXT_HANDLE, 5}, {XP_UI_BITMAP, 1001}};
static const Commands percent{{XP_UI_FILL, 0}, {XP_UI_TEXT_HANDLE, 5}, {XP_UI_BITMAP, 1001}};
static const Commands keypad{{XP_UI_FILL, 0}, {XP_UI_TEXT_HANDLE, 30}, {XP_UI_BITMAP, 41}, {XP_UI_BITMAP, 42}};
static Commands clear(Commands commands) {
  commands[0].first = XP_UI_CLEAR;
  return commands;
}

int main() {
  const Case named[] = {
      {"confirmation is shown, replayed and cancelled", "rvcbdCpbdx", 0, false, false, confirmation},
      {"delete is cancelled into its origin", "rx", 0, true, false, confirmation},
      {"delete is confirmed into its origin", "ry", 0, true, false, confirmation},
      {"other confirmation leaves no origin", "ry", 0, false, false, confirmation},
      {"delete without a painted row leaves no origin", "rz", 0, true, false, confirmation},
      {"delete without a body leaves no origin", "r!y", 0, true, false, confirmation, "labels"},
      {"delete retires below a newer screen", "rsy", 0, true, false, confirmation},
      {"captured confirmation survives its owner", "rCxpbpb", 0, true, false, confirmation},
      {"interval over a suspended list", "rvcdCpbrrvx", 1, false, true, interval},
      {"captured interval survives its owner", "rCxpb", 1, false, true, interval},
      {"interval without a list is refused", "rvrx", 1, false, false, interval},
      {"interval that clears drops its parent", "rvCpdrx", 1, false, true, clear(interval)},
      {"list row is refused", "!r.rx", 1, false, true, interval, "parent-row"},
      {"list row is refused on replay", "r!vC.vx", 1, false, true, interval, "parent-row"},
      {"percent over the restored page", "rvcdCpbdrvx", 2, false, false, percent},
      {"percent over a page with one use", "r!vcCpbdx", 2, false, false, percent, "page-once"},
      {"percent page is refused", "!r.r!vC.vx", 2, false, false, percent, "page-refused"},
      {"percent page cannot be prepared again", "rC!p.pvx", 2, false, false, percent, "page-lost"},
      {"percent that clears drops its page", "rvCpx", 2, false, false, clear(percent)},
      {"percent keypad", "rvCpdx", 2, false, false, keypad},
      {"keypad handles outside the reader are labels", "rvCdx", 1, false, true, keypad},
      {"pixel digest differs", "r!vC.vx", 0, false, false, confirmation, "digest"},
      {"pixel digest differs after release", "rC!p.pbvx", 1, false, true, interval, "digest"},
      {"another source is displayed", "rsvCkvx", 1, false, true, interval},
      {"a new frame begins over another source", "rsrvx", 1, false, true, interval},
      {"installation fails", "r!r.vrvx", 0, true, false, confirmation, "install"},
      {"recording fails", "r!r.vrvx", 1, false, true, interval, "record-fail"},
      {"transfer is interrupted", "r!r.vrvx", 1, false, true, interval, "interrupted"},
      {"buffered path", "!rv.rvx", 0, false, false, confirmation, "buffered"},
      {"labels are missing on replay", "r!vC.vx", 2, false, false, keypad, "labels"},
      {"footer labels are missing", "r!vCd.vx", 1, false, true, {{XP_UI_FILL, 0}, {XP_UI_BITMAP, 1001}}, "labels"},
      {"one label is missing", "rvCx", 0, false, false, {{XP_UI_CLEAR, 0}, {XP_UI_TEXT_HANDLE, 99}}},
      {"inline text cannot be copied", "rvCx", 0, false, false, {{XP_UI_CLEAR, 0}, {XP_UI_TEXT, 0}}},
      {"no resources", "rvCpx", 0, false, false, {{XP_UI_CLEAR, 0}}},
      {"empty scene", "rvx", 0, false, false, {}},
      {"labels and orientation change after capture", "rCalpblavx", 1, false, true, interval},
      {"message and options above the dialog", "rmovCpx", 0, false, false, confirmation},
      {"progress above the dialog cannot be copied", "rgvCrvx", 0, false, false, confirmation},
      {"screenshot while installed", "rwveCx", 0, false, false, confirmation},
      {"no operands", "rvx", 0, false, false, confirmation, "", false},
      {"percent without its reader is refused", "rvx", 2, false, false, percent, "", true, false},
  };
  for (const auto& test : named) {
    std::string shown;
    check(test, -1, 0, &shown);
    printf("%s%s\n", test.name.c_str(), shown.c_str());
    sweep(test);
  }

  // The viewer lends no layout and owns the frame it receives.
  for (int refused : {0, 1}) {
    trace.clear();
    attempts = 0;
    deny = refused;
    std::unique_ptr<ListBandPresentation> frame(static_cast<ListBandPresentation*>(
        const_cast<void*>(xp_native_dialog_begin(nullptr, "Delete?", "cover.bmp", 1, nullptr))));
    CHECK(bool(frame) == !refused);
    printf("viewer confirmation%s\n", trace.c_str());
  }
  deny = 0;

  // A kept delete question lends the receipt of its picture and gets detached rows.
  for (const char* fault : {"", "digest", "frame"}) {
    alignas(void*) uint8_t layout[sizeof(ListBandPresentation::Receipt)]{};
    trace.clear();
    scenario = fault;
    attempts = 0;
    deny = scenario == "frame";
    DetachedRows rows;
    const void* lent = xp_native_dialog_begin(layout, "Heading", "A book", 1, &rows);
    CHECK(lent == (*fault ? nullptr : &rows) && !!rows == !*fault);
    CHECK(trace.find(" Heading 1 A book") == 0);
    rows.reset();
    scenario.clear();
    deny = 0;
  }

  // Rust also refuses the calls that the native callback never received.
  {
    Session session(named[0]);
    session.step('r');
    DetachedRows out;
    CHECK(session.intact && !p25_replay(nullptr, Session::visit, &session, nullptr, false));
    CHECK(!p25_replay(session.layout, nullptr, nullptr, nullptr, false));
    CHECK(!p25_replay(session.layout, Session::visit, &session, &out, true) && !out);
    CHECK(p25_replay(session.layout, nullptr, nullptr, &out, true) && out);
  }

  // Generated lifetimes. Every exit is last, as in Dialog::exit and Percent::drop.
  std::mt19937 random(25);
  const auto pick = [&](unsigned n) { return random() % n; };
  static constexpr const char* faults[] = {"digest",    "install",   "record-fail",  "interrupted", "buffered",
                                           "page-once", "page-lost", "page-refused", "parent-row",  "labels"};
  static constexpr int kinds[] = {XP_UI_FILL, XP_UI_TEXT_HANDLE, XP_UI_TEXT_HANDLE, XP_UI_BITMAP, XP_UI_PAGE,
                                  XP_UI_CLIP, XP_UI_POP,         XP_UI_TEXT,        XP_UI_CLEAR};
  static constexpr uint32_t handles[] = {1, 2, 5, 26, 30, 40, 41, 42, 99, 1000, 1001, 1002, 1003};
  for (unsigned i = 0; i < 20000; ++i) {
    Case test;
    test.name = "generated " + std::to_string(i);
    test.kind = pick(3);
    test.erase = pick(2);
    test.suspended = pick(4);
    test.fault = faults[pick(std::size(faults))];
    test.commands.push_back({pick(3) ? (test.kind ? XP_UI_FILL : XP_UI_CLEAR) : kinds[pick(std::size(kinds))], 1});
    for (unsigned n = pick(9); n; --n)
      test.commands.push_back({kinds[pick(pick(8) ? 7 : std::size(kinds))], handles[pick(std::size(handles))]});
    test.steps = "r";
    static constexpr char ops[] = "rrvvcCCpbdskalmog!.we";
    for (unsigned n = 3 + pick(12); n; --n) test.steps += ops[pick(sizeof(ops) - 1)];
    test.steps += pick(2) ? "x" : "y";
    for (unsigned n = pick(4); n; --n) test.steps += "pbd"[pick(3)];
    const auto counts = check(test);
    const unsigned step = pick(counts.size());
    if (counts[step]) check(test, step, 1 + pick(counts[step]));
  }
  printf("reached in all cases:");
  for (const auto& [result, count] : outcomes) printf(" %s: %u,", result.c_str(), count);
  printf("\n%016llx in %u cases\n", static_cast<unsigned long long>(digest), cases);
}
