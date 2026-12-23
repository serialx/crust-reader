// Run the shipping C++ receipt and the Rust recipe through the same scripted world.
#include "World.h"

struct Rect {
  const char* message;
};
class GfxRenderer {
 public:
  const XpUiRecorder* recorder = nullptr;
  XpUiPlan* plan = nullptr;
  const GfxRenderer& getFontMap() const { return *this; }
  const XpLoadedFonts* raw() const {
    static XpLoadedFonts fonts{};
    return &fonts;
  }
  int getOrientation() const {
    trace << " orientation";
    return script.orientation;
  }
  struct RecordScope {
    GfxRenderer& renderer;
    RecordScope(GfxRenderer& r, XpUiPlan& plan, const XpUiRecorder* recorder = nullptr) : renderer(r) {
      CHECK(!r.plan);
      r.plan = &plan;
      r.recorder = recorder;
      p26_scope(recorder);
    }
    ~RecordScope() {
      renderer.plan = nullptr;
      p26_unscope();
    }
  };
  bool drawUiScene(const XpUiScene& scene) { return p26_scene(plan, &scene, recorder); }
  void drawUiText(const XpUiCommand& c, XpUiRect, const char* label) { p26_text(&c, label); }
};
static GfxRenderer renderer;
void OptionPopup::paintFrozenDialog(GfxRenderer&, int selected) const { p26_dialog(this, selected); }
static void drawReaderToolbarIcon(GfxRenderer&, uint32_t icon, XpUiRect, XpUiRect) { p26_icon(icon); }
struct BaseTheme {
  static Rect popupBounds(GfxRenderer&, const char* message) { return {message}; }
  static void paintPopup(GfxRenderer&, const char* message, const Rect&) { p26_message(message); }
  static void paintPopupProgress(GfxRenderer&, const Rect& box, int value) { p26_progress(box.message, value); }
};
constexpr int UI_12_FONT_ID = 12;
struct UiScale {
  int bodyFontId;
};
static UiScale uiScaleSpec() { return {14}; }
#define LOG_ERR(...) (trace << " degraded")
#define LOG_DBG(...) ((void)0)
template <class T>
static std::unique_ptr<T> makeUniqueNoThrow(size_t count = 0) {
  if constexpr (std::is_array_v<T>) {
    return allocate("commands", count * sizeof(std::remove_extent_t<T>)) ? std::make_unique<T>(count) : nullptr;
  } else {
    // The host size of the layer owner is not the size on the C3.
    return allocate("layers", 0) ? std::make_unique<T>() : nullptr;
  }
}

struct NativeSource {
  Ptr32<void> owner;
  uint32_t replay;
};
constexpr uint32_t replay = 0x7e57;
extern "C" bool p26_borrow(const NativeSource* source) {
  CHECK(source->owner == static_cast<const void*>(source) && source->replay == replay);
  trace << " pending";
  return script.pending;
}
static bool borrowPendingToolbar(const NativeSource& source, PresentationSource::Use, void*) {
  return p26_borrow(&source);
}

// The Rust side reaches the same world without a native object.
extern "C" {
uint8_t* p26_space() { return space; }
bool p26_layers() { return allocate("layers", 0); }
bool p26_commands(size_t bytes) { return allocate("commands", bytes); }
uint32_t p26_generation() { return fontTableGeneration.load(); }
uint8_t p26_orientation() { return renderer.getOrientation(); }
void p26_degraded() { LOG_ERR("FBF"); }
int32_t p26_selection(const OptionPopup* dialog) { return dialog->currentSelection(); }
void p26_panel(uint16_t* width, uint16_t* height) {
  *width = residentpanel::width();
  *height = residentpanel::height();
}
}

#include "native.inc"

static ReaderActionLabels actionLabels() {
  ReaderActionLabels labels;
  static constexpr const char* messages[] = {"Saving", "Syncing"};
  for (unsigned i = 0; i < script.actions; ++i) labels.messages[i] = messages[i];
  labels.progress[0] = script.actions == 2 ? 40 : ReaderActionLabels::noProgress;
  if (script.actions == 2) labels.progress[1] = 0;
  return labels;
}
// Stands in for directRows: only the shared page is prepared between these calls.
extern "C" bool p26_page(ReaderActionLabels* actions, uint32_t* image) {
  trace << " page";
  *actions = actionLabels();
  *image = script.image;
  return script.page;
}
bool ToolbarReceipt::directRows(PresentationSource::Use, void*, DetachedRows*, bool) {
  ReaderActionLabels actions;
  uint32_t image;
  ToolbarPlan overlay;
  return p26_page(&actions, &image) && recordPlan(overlay, &actions, script.budget, image);
}
extern "C" uint32_t p26_image() {
  trace << " image";
  return script.image;
}

struct Toolbar {
  XpUiScene scene{};
  Drawing drawing{};
  XpUiPaint paint{};
  Toolbar() {
    paint.context = &drawing;
    paint.resource_valid = [](void* raw, uint32_t handle, uint32_t generation) -> uint8_t {
      return generation == 1 && ((handle >= XP_UI_READER_TOOL_CONTENTS && handle <= XP_UI_READER_TOOL_NEXT) ||
                                 xp_epub_toolbar_text(&static_cast<Drawing*>(raw)->labels, handle));
    };
    paint.resource = [](void* raw, const XpGlyphTarget*, const XpUiCommand* c, XpUiRect) {
      if (c->kind == XP_UI_BITMAP) return p26_icon(c->resource);
      p26_text(c, xp_epub_toolbar_text(&static_cast<Drawing*>(raw)->labels, c->resource));
    };
  }
};
struct Shape {
  int kind = 1;
  unsigned title = 12;
  size_t spare = 4096;
  bool dialog = false;
};
static constexpr size_t arenaAt = 8192;
static Toolbar toolbar;

static void build(const Shape& shape) {
  memset(space, 0xa5, sizeof(space));
  auto* text = reinterpret_cast<char*>(space + 512);
  auto put = [&](const std::string& value) {
    char* out = text;
    CHECK(reinterpret_cast<uint8_t*>(text) + value.size() + 1 < space + arenaAt);
    memcpy(text, value.c_str(), value.size() + 1);
    text += value.size() + 1;
    return out;
  };
  auto& labels = toolbar.drawing.labels = {};
  std::string title;
  for (unsigned i = 0; i < shape.title; ++i) title += char('a' + i % 26);
  labels.title = bookTitle = put(title);
  labels.progress = put("12/340 4%");
  labels.header = put("Contents");
  labels.page = put("2/7");
  for (int i = 0; i < 6; ++i) labels.rows[i] = put(i == 3 ? "" : "row" + std::to_string(i));

  auto* commands = reinterpret_cast<XpUiCommand*>(space + arenaAt);
  unsigned n = 0;
  auto add = [&](uint8_t kind, uint32_t resource, int32_t font) {
    const int16_t y = 10 * n;
    const auto v = uint8_t(n);
    // Text ranges and generations are fixed for toolbar scenes.
    commands[n++] = {{int16_t(-3), y, int16_t(480 - n), 30},
                     resource,
                     1,
                     font,
                     0,
                     0,
                     kind,
                     uint8_t(v % 5),
                     uint8_t(v + 1),
                     uint8_t(v % 3),
                     uint8_t(v % 2),
                     uint8_t(v % 4),
                     uint8_t(1 + v % 2),
                     15};
  };
  auto tools = [&] {
    add(XP_UI_FILL, 0, 0);
    add(XP_UI_TEXT_HANDLE, XP_UI_READER_TITLE, 12);
    add(XP_UI_TEXT_HANDLE, XP_UI_READER_PROGRESS, -7);
    for (uint32_t icon = XP_UI_READER_TOOL_CONTENTS; icon <= XP_UI_READER_TOOL_NEXT; ++icon) add(XP_UI_BITMAP, icon, 0);
  };
  switch (shape.kind) {
    case 0:
      break;
    case 1:
      tools();
      break;
    case 2:
      add(XP_UI_FILL, 7, 0);
      add(XP_UI_TEXT_HANDLE, XP_UI_READER_HEADER, 14);
      for (uint32_t row = 1; row <= 6; ++row) add(XP_UI_TEXT_HANDLE, row, row % 2 ? 14 : 10);
      add(XP_UI_TEXT_HANDLE, XP_UI_READER_PANEL_PAGE, 10);
      tools();
      break;
    case 3:  // the last command with a handle is the one that gets the copy
      tools();
      add(XP_UI_TEXT_HANDLE, XP_UI_READER_PROGRESS, 10);
      add(XP_UI_TEXT_HANDLE, XP_UI_READER_TITLE, 14);
      break;
    case 4:  // a row without a label, after other entries were already rewritten
      tools();
      add(XP_UI_TEXT_HANDLE, 8, 14);
      add(XP_UI_STROKE, 0, 0);
      break;
    case 5:  // an icon the toolbar does not own
      add(XP_UI_TEXT_HANDLE, XP_UI_READER_TITLE, 12);
      add(XP_UI_BITMAP, XP_UI_READER_DELETE_ICON, 0);
      break;
    case 6:
      add(XP_UI_TEXT_HANDLE, XP_UI_READER_TITLE, 12);
      break;
    case 7:
      add(XP_UI_BITMAP, XP_UI_READER_PANEL_PAGE, 0);
      break;
    case 8:
      add(XP_UI_TEXT_HANDLE, XP_UI_READER_PANEL_PAGE, 10);
      add(XP_UI_TEXT_HANDLE, XP_UI_READER_TITLE, 12);
      add(XP_UI_TEXT_HANDLE, XP_UI_READER_PROGRESS, 10);
      break;
    default:
      CHECK(false);
  }
  toolbar.scene = {commands, nullptr, nullptr, 1, uint16_t(n), 0, 0, XP_UI_NONE, 0};
  toolbar.drawing.spare = reinterpret_cast<uint8_t*>(commands + n);
  toolbar.drawing.bytes = shape.spare;
  CHECK(toolbar.drawing.spare + shape.spare <= space + sizeof(space));
}

extern "C" void* p26_rust_save(void* reader, const XpUiScene*, Drawing*, const ReaderActionLabels*, const OptionPopup*,
                               uint32_t image);
extern "C" void* p26_rust_prepare(void* reader, const XpUiScene*, Drawing*, const ReaderActionLabels*,
                                  const OptionPopup*, size_t budget, size_t staged);
extern "C" bool p26_rust_replay(void* receipt, bool live, size_t budget);

static void use(void*, PresentationRows&) {}
struct Run {
  bool rust;
  ToolbarReceipt* receipt = nullptr;

  void capture(bool prepare, const OptionPopup* dialog) {
    const auto labels = actionLabels();
    auto* reader = space + 16;
    auto& [scene, drawing, paint] = toolbar;
    if (rust) {
      receipt = static_cast<ToolbarReceipt*>(
          prepare ? p26_rust_prepare(reader, &scene, &drawing, &labels, dialog, script.budget, script.staged)
                  : p26_rust_save(reader, &scene, &drawing, &labels, dialog, script.image));
    } else {
      receipt = prepare ? prepareReceipt(reader, &scene, &paint, dialog, &labels, script.budget, script.staged)
                        : ToolbarReceipt::save(reader, scene, paint, &labels, dialog, script.image);
    }
  }

  bool replayOnce(bool live) {
    if (rust) return p26_rust_replay(receipt, live, script.budget);
    DetachedRows rows;
    return ToolbarReceipt::replay(receipt, live ? use : nullptr, nullptr, live ? nullptr : &rows, true);
  }

  void describe() const {
    trace << (receipt ? " = saved" : " = refused");
    if (!receipt) return;
    // Padding is not part of the receipt.
    memset(reinterpret_cast<uint8_t*>(receipt) + 34, 0, 2);
    const auto& r = *receipt;
    trace << " at " << reinterpret_cast<const uint8_t*>(receipt) - (space + arenaAt) << " count " << r.count
          << " selection " << r.selection << " orientation " << int(r.orientation) << (r.reopenTitle ? " reopen" : "")
          << std::hex << " crc " << r.titleCrc << " identity " << r.sourceIdentity << std::dec;
    for (unsigned i = 0; i < r.count; ++i) {
      const auto& c = r.commands[i];
      if (c.kind == XP_UI_TEXT_HANDLE) {
        const char* label = c.label;
        const auto at = label ? reinterpret_cast<const uint8_t*>(label) - (space + arenaAt) : 0;
        trace << " | " << i << (!label ? " none" : at >= 0 ? " copy " : " lent ") << (label ? label : "");
      }
    }
  }
};

struct Step {
  Script script;
  bool live = false;
  int title = 0;  // 1: other bytes, 2: one more character, 3: one less
};
struct Case {
  std::string name;
  Shape shape;
  Script save;
  bool prepare = false;
  std::vector<Step> steps;
};

static std::string play(const Case& c, bool rust, std::string& memory) {
  trace.str("");
  build(c.shape);
  // The scene must be read before the first handle is rewritten.
  Run run{rust};
  fontTableGeneration = 5;
  play(c.save);
  run.capture(c.prepare, c.shape.dialog ? popupAt(0) : nullptr);
  run.describe();
  memory.assign(reinterpret_cast<char*>(space), sizeof(space));
  for (const auto& step : c.steps) {
    if (!run.receipt) break;
    play(step.script);
    // An open book keeps its own title. The saved label must not follow it.
    std::string title(c.shape.title, 0);
    for (unsigned i = 0; i < title.size(); ++i) title[i] = char('a' + i % 26);
    if (step.title == 1 && !title.empty()) title.back() ^= 1;
    if (step.title == 2) title += 'z';
    if (step.title == 3 && !title.empty()) title.pop_back();
    bookTitle = title.c_str();
    trace << "\n   ";
    const bool ok = run.replayOnce(step.live);
    trace << (ok ? " = replayed" : " = refused");
  }
  CHECK(!livePlans);
  CHECK(!memcmp(memory.data(), space, sizeof(space)));
  return trace.str();
}

static uint64_t digest = 14695981039346656037u;
static unsigned count;
static std::string check(const Case& c) {
  std::string memory, other;
  const auto native = play(c, false, memory), rust = play(c, true, other);
  if (native != rust || memory != other) {
    std::fprintf(stderr, "%s%s\nC++ %s\nRust%s\n", c.name.c_str(), native == rust ? ": arena bytes differ" : "",
                 native.c_str(), rust.c_str());
    std::exit(1);
  }
  for (unsigned char byte : native + memory) digest = (digest ^ byte) * 1099511628211u;
  ++count;
  return native;
}

static Script with(void (*change)(Script&)) {
  Script s;
  change(s);
  return s;
}
static size_t spareFor(const Shape& shape, size_t strings) {
  build(shape);
  // Fits exactly: compact commands, receipt and `strings` bytes.
  const size_t commands = toolbar.scene.command_count;
  const size_t need = commands * 24 + 36 + strings, scene = commands * sizeof(XpUiCommand);
  return need > scene ? need - scene : 0;
}

static std::vector<Case> directed() {
  std::vector<Case> all;
  const Step same{};
  auto add = [&](const char* name, Shape shape, Script save, bool prepare, std::vector<Step> steps) {
    all.push_back({name, shape, save, prepare, std::move(steps)});
  };
  const Shape bar{1}, panel{2}, last{3}, picker{2, 12, 4096, true};
  // "12/340 4%" and "2/7" with their terminators.
  const size_t progress = 10, indicator = 4;
  Shape longTitle{1, 400, 0};
  longTitle.spare = spareFor(longTitle, progress + 400);
  Shape titleFits = longTitle;
  ++titleFits.spare;
  // Three labels save too little space for the receipt and its strings.
  Shape tight{8, 5, 0};
  tight.spare = spareFor(tight, progress + indicator);
  Shape noPage = tight, noProgress = tight, noReceipt = tight;
  --noPage.spare;
  noProgress.spare = spareFor(tight, progress - 1);
  noReceipt.spare = 0;
  // A panel saves 8 B per command, enough for both strings without a spare tail.
  const Shape noTail{2, 100, 0};
  Shape one{7, 0, 28}, oneShort{7, 0, 27};  // 24 B + 36 B in 32 B and a spare tail

  add("toolbar", bar, {}, true, {same, {{}, true}});
  add("panel with rows and page", panel, with([](Script& s) { s.actions = 2; }), true,
      {{with([](Script& s) { s.actions = 2; })}});
  add("dialog over one message", picker, with([](Script& s) { s.actions = 1; }), true,
      {{with([](Script& s) { s.actions = 1, s.selection = 9; })}});
  add("last title and progress own the copy", last, {}, false, {same});
  add("empty scene", {0}, {}, false, {same});
  add("receipt fits exactly", one, {}, false, {});
  add("receipt one byte short", oneShort, {}, false, {});
  add("no room for receipt", noReceipt, {}, false, {});
  add("no room for progress", noProgress, {}, false, {});
  add("no room for page", noPage, {}, false, {});
  add("title fits exactly", titleFits, {}, false, {same, {{}, false, 1}});
  add("title one byte short", longTitle, {}, false,
      {same,
       {{}, true},
       {{}, false, 1},
       {{}, false, 2},
       {{}, false, 3},
       {with([](Script& s) { s.reads = 0; })},
       {with([](Script& s) { s.reads = 2; })},
       same});
  add("only the title is left out", tight, {}, false, {same, {{}, false, 1}});
  add("panel without a spare tail", noTail, {}, false, {same, {{}, false, 1}});
  add("missing label", {4}, {}, false, {});
  add("missing label while live", {4}, {}, true, {});
  add("foreign icon", {5}, {}, false, {same});

  add("save without font lease", bar, with([](Script& s) { s.lease = 1; }), false, {});
  add("layers denied", bar, with([](Script& s) { s.deny = 1; }), true, {});
  add("first plan denied", bar, with([](Script& s) { s.deny = 2; }), true, {});
  add("second plan denied", picker, with([](Script& s) { s.deny = 3, s.load = XP_FONT_SCREEN_RELOADED; }), true, {});
  add("staged receipt uses the budget", bar, with([](Script& s) { s.staged = s.budget; }), true, {});
  add("one byte left", bar, with([](Script& s) { s.staged = s.budget - 1; }), true, {});

  struct Fonts {
    const char* name;
    void (*change)(Script&);
  };
  static constexpr Fonts fonts[] = {
      {"resident", [](Script& s) { s.load = XP_FONT_SCREEN_RESIDENT; }},
      {"resident, tables moved by load", [](Script& s) { s.load = XP_FONT_SCREEN_RESIDENT, s.bump = InLoad; }},
      {"bound, tables moved by load", [](Script& s) { s.bump = InLoad; }},
      {"degraded", [](Script& s) { s.load = XP_FONT_SCREEN_DEGRADED; }},
      {"load failed", [](Script& s) { s.load = XP_FONT_SCREEN_FAILED; }},
      {"no metrics", [](Script& s) { s.metrics = 0; }},
      {"scan failed", [](Script& s) { s.scan = 0; }},
      {"tables moved by scan", [](Script& s) { s.load = XP_FONT_SCREEN_RESIDENT, s.bump = InScan; }},
      {"tables moved by scene", [](Script& s) { s.bump = InScene; }},
      {"scene refused", [](Script& s) { s.sceneFail = 1; }},
      {"plan refused", [](Script& s) { s.planFail = 1; }},
      {"reloaded", [](Script& s) { s.load = XP_FONT_SCREEN_RELOADED, s.bump = InLoad | InPin; }},
      {"pin failed", [](Script& s) { s.load = XP_FONT_SCREEN_RELOADED, s.pin = 0; }},
      {"pinned scan did not end", [](Script& s) { s.load = XP_FONT_SCREEN_RELOADED, s.end = 0; }},
      {"retry exhausted by scene", [](Script& s) { s.load = XP_FONT_SCREEN_RELOADED, s.sceneFail = 2; }},
      {"retry exhausted by plan", [](Script& s) { s.load = XP_FONT_SCREEN_RELOADED, s.planFail = 2; }},
      {"retry exhausted by tables", [](Script& s) { s.load = XP_FONT_SCREEN_RELOADED, s.bump = InRetryScene; }},
      {"retry exhausted by end", [](Script& s) { s.load = XP_FONT_SCREEN_RELOADED, s.bump = InEnd; }},
  };
  for (const auto& f : fonts) add(f.name, {6}, with(f.change), true, {{with(f.change)}, same});

  add("replay refusals", picker, {}, false,
      {{with([](Script& s) { s.deny = 1; })},
       {with([](Script& s) { s.deny = 2; })},
       {with([](Script& s) { s.deny = 3, s.load = XP_FONT_SCREEN_RELOADED; })},
       {with([](Script& s) { s.lease = 1; })},
       {with([](Script& s) { s.faces = 1; })},
       {with([](Script& s) { s.image = 1; })},
       {with([](Script& s) { s.actions = 1; })},
       {with([](Script& s) { s.page = 0; })},
       {with([](Script& s) { s.orientation = 2; })},
       {with([](Script& s) { s.open = 0; })},
       {with([](Script& s) { s.open = 2; })},
       {with([](Script& s) { s.pending = 1; }), true},
       {with([](Script& s) { s.pending = 1; })},
       {with([](Script& s) { s.pending = 1, s.orientation = 2; }), true},
       same});
  add("same placeholders", panel, with([](Script& s) { s.image = 0x1234567; }), false,
      {{with([](Script& s) { s.image = 0x1234567; })}, same});
  // Eight commands expand to 264 charged bytes.
  add("replay budget", bar, {}, false,
      {{with([](Script& s) { s.budget = 263; })}, {with([](Script& s) { s.budget = 264; })}, {with([](Script& s) {
         s.budget = 265;
       })}});
  return all;
}

static uint32_t next() {
  static uint32_t state = 0x2612;
  state ^= state << 13;
  state ^= state >> 17;
  state ^= state << 5;
  return state;
}
static uint32_t rare(uint32_t usual, uint32_t range) { return next() % 8 ? usual : next() % range; }
static Script randomScript() {
  Script s;
  s.deny = rare(0, 5);
  s.load = rare(next() % 2 ? XP_FONT_SCREEN_RELOADED : XP_FONT_SCREEN_BOUND, 5);
  s.scan = next() % 20 != 0;
  s.pin = next() % 20 != 0;
  s.end = next() % 20 != 0;
  s.metrics = rare(1, 2);
  s.sceneFail = rare(0, 4);
  s.planFail = rare(0, 4);
  s.bump = rare(0, 64);
  s.lease = next() % 20 == 0;
  s.faces = rare(0, 2);
  s.image = rare(0, 3);
  s.orientation = rare(1, 4);
  s.pending = rare(0, 2);
  s.open = rare(1, 3);
  s.selection = rare(3, 16);
  s.reads = rare(1, 3);
  s.actions = rare(0, 3);
  s.page = next() % 20 != 0;
  s.budget = rare(20000, 600);
  s.staged = rare(0, 700);
  return s;
}

extern "C" void p26_driver(bool rust, bool opening, bool pageLoan, bool previous, uint32_t pages, bool commit,
                           bool popup, uint32_t stages);
static Script driverScripts[2];
static unsigned renders;
static Shape driverShape;
// The Rust driver builds a new scene for each attempt.
extern "C" void p26_render(const XpUiScene** scene, const XpUiPaint** paint) {
  build(driverShape);
  play(driverScripts[renders++ ? 1 : 0]);
  *scene = &toolbar.scene;
  *paint = &toolbar.paint;
}
extern "C" void p26_note(const char* event) { trace << (*event == '\n' ? "" : " ") << event; }
extern "C" bool p26_capture(bool rust, const OptionPopup* dialog) {
  Run run{rust};
  run.capture(true, dialog);
  run.describe();
  return run.receipt;
}
extern "C" const OptionPopup* p26_open() { return popupAt(0); }

static std::string drive(bool rust, unsigned bits, const Script (&scripts)[2]) {
  trace.str("");
  trace << (bits & 1 ? " open" : " replace");
  renders = 0;
  driverShape = {2, 12, 4096, bool(bits & 16)};
  driverScripts[0] = scripts[0];
  driverScripts[1] = scripts[1];
  p26_driver(rust, bits & 1, bits & 2, bits & 4, bits >> 5 & 15, bits & 8, bits & 16, bits >> 9 & 3);
  CHECK(!livePlans);
  return trace.str();
}
static std::string driver(unsigned bits, const Script (&scripts)[2]) {
  const auto native = drive(false, bits, scripts), rust = drive(true, bits, scripts);
  if (native != rust) {
    std::fprintf(stderr, "driver %u\nC++ %s\nRust%s\n", bits, native.c_str(), rust.c_str());
    std::exit(1);
  }
  for (unsigned char byte : native) digest = (digest ^ byte) * 1099511628211u;
  ++count;
  return native;
}

int main() {
  for (const auto& c : directed()) std::printf("%s\n   %s\n", c.name.c_str(), check(c).c_str());

  Script denied;
  denied.deny = 2;
  struct Drive {
    const char* name;
    unsigned bits;
    Script scripts[2];
  };
  const Drive drives[] = {
      {"driver: first attempt", 2 | 8, {}},
      {"driver: caches released, second attempt", 4 | 8, {denied, {}}},
      {"driver: retry exhausted", 2 | 4 | 8 | 16, {denied, denied}},
      {"driver: transfer interrupted", 2 | 4, {}},
      {"driver: source lost twice", 8 | 5 << 5, {}},
      {"driver: page refused twice", 8 | 10 << 5, {}},
      {"driver: staging refused once", 4 | 8 | 1 << 9, {}},
  };
  for (const auto& d : drives) std::printf("%s\n   %s\n", d.name, driver(d.bits, d.scripts).c_str());

  // Every spare size around the exact fits, with and without a transient title.
  for (int kind = 0; kind < 9; ++kind) {
    for (unsigned title : {0u, 1u, 40u}) {
      Shape shape{kind, title};
      for (shape.spare = 0; shape.spare < 160; ++shape.spare)
        check({"spare " + std::to_string(kind) + ' ' + std::to_string(shape.spare),
               shape,
               {},
               false,
               {Step{}, {{}, false, 1}}});
    }
  }
  for (unsigned i = 0; i < 20000; ++i) {
    Case c;
    c.name = "random " + std::to_string(i);
    c.shape = {int(next() % 9), next() % 60, next() % 2 ? 4096 : next() % 200, next() % 3 == 0};
    c.save = next() % 2 ? Script{} : randomScript();
    c.prepare = next() % 2;
    for (unsigned n = next() % 3; n < 3; ++n) c.steps.push_back({randomScript(), next() % 2 == 0, int(rare(0, 4))});
    check(c);
  }
  for (unsigned bits = 0; bits < 2048; ++bits) {
    const Script scripts[] = {next() % 2 ? denied : randomScript(), next() % 2 ? denied : Script{}};
    driver(bits, scripts);
  }
  std::printf("%u cases, trace %016llx\n", count, static_cast<unsigned long long>(digest));
}
