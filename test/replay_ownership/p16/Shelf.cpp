#include "Native.h"

namespace fui = freeink::ui;
extern "C" void complete_shelf(void*, uint8_t, bool, uint16_t, const XpUiCommand*, const void*, void*);
// Only the reader children reach the menu rebuild.
extern "C" void* underlay(const void*, uint16_t, void*) { abort(); }

// A header painter that leaves its scratch dirty, like the real layout and controls.
static int liveHeaders;
struct LibraryHeader {
  LibraryHeader(const char* title, XpLibraryHeader& hits)
      : renderer(::renderer), textTarget(renderer), title(title), frame(hits) {
    assert(!liveHeaders++);
  }
  ~LibraryHeader() { --liveHeaders; }
  GfxRenderer& renderer;
  fui::GfxRendererTarget textTarget;
  const char* title;
  XpLibraryHeader& frame;
  int controls = 0;
  fui::Rect prepareHeader(const XpUiCommand&, const HeaderSample* sample) {
    assert(sample->battery == 81 && !controls);
    return {1, 2, 3, 4};
  }
  void drawHeader(fui::Rect band, RecordingUiTarget&, bool publish) {
    assert(band.width == 3 && !controls);
    controls = 3;
    note(title, publish);
    note("live-header");
  }
};
static_assert(sizeof(LibraryHeader) <= sizeof(XpLibraryHeader::scratch));
static bool librarySleepHeader(GfxRenderer&, ListBandPresentation&, const XpUiCommand&, XpUiRect,
                               const SleepListLeaf& leaf) {
  note(leaf.labels[0]);
  note("copied-header");
  return true;
}
static bool librarySleepMark(GfxRenderer&, ListBandPresentation&, const XpUiCommand&, XpUiRect,
                             const SleepListLeaf& leaf) {
  note("mark", leaf.back);
  return true;
}
#include "library.inc"

// Header and footer handles use the entries below and above this one.
static constexpr int ROW = 5;
static XpLibraryHeader header;
static XpLibraryBinding binding{&header, labels};

static bool publish(uint8_t kind, bool folder = false) {
  renderer.current = nullptr;
  memset(slot, 0xa5, sizeof(slot));
  XpUiScene scene{commands, nullptr, nullptr, 1, 4};
  ListBandPresentation frame(renderer, scene);
  auto args = resources(kind, slot);
  args.flags = folder;
  if (!prepareReaderList(frame, scene, {&binding}, args)) return false;
  complete_shelf(slot, kind, folder, 4, commands, labels, kind == LIBRARY ? &header : nullptr);
  renderer.current = reinterpret_cast<PresentationSource*>(slot);
  return true;
}

// Each loan constructs the header again, so no earlier contents may matter.
static void dirty(uint8_t value) { memset(header.scratch, value, sizeof(header.scratch)); }

static void check(uint8_t kind) {
  const bool library = kind == LIBRARY;
  commands[1].resource = library ? XP_UI_LIBRARY_HEADER : XP_UI_FILE_HEADER_FOLDER;
  commands[3].resource = library ? XP_UI_LIBRARY_FOOTER : XP_UI_FILE_FOOTER;
  deny = attempts = 0;
  scenario.clear();
  labels[commands[1].resource & 0xff] = "Header";
  std::string row = "Row";
  labels[ROW] = row.c_str();
  for (int i = 0; i < 4; ++i) labels[0x20 + i] = "Hint";
  dirty(0xa5);
  trace.clear();
  assert(publish(kind) && noted("Header", 1) && noted("Row"));
  const auto& source = *renderer.current;
  assert(source.owner == slot && source.replay == stored());
  refuse(source);

  // Every live visit resolves labels again and, for Library, borrows the same scratch.
  for (int value : {0x00, 0x5a, 0xff}) {
    dirty(value);
    trace.clear();
    row = std::string("Row") + static_cast<char>('a' + (value & 7));
    labels[ROW] = row.c_str();
    assert(source.withPresentationRows(use, nullptr));
    assert(noted("Header", 1) && noted(row.c_str()) && noted("Hint") && noted("visit"));
    assert(noted("live-header") == library && !noted("copied-header") && !liveHeaders);
  }

  // One frozen plan still borrows the scratch. A copy must own its header.
  trace.clear();
  assert(source.captureDetachedRows(output) && !output.canReleasePixels() && noted("live-header") == library);
  output.reset();
  dirty(0x33);
  attempts = 0;
  assert(source.captureDetachedRows(output, true) && output.canReleasePixels());
  const int copies = attempts;
  assert(copies > 1 && output.releasePixels());
  const std::string old = row;
  row.assign("Bad");
  labels[ROW] = row.c_str();
  const auto saved = commands[2];
  commands[2].kind = 0xff;
  trace.clear();
  assert(output.prepare() && noted(old.c_str()) && !noted("Bad"));
  assert(!noted("live-header") && noted("copied-header") == library);
  for (auto byte : header.scratch) assert(byte == 0x33);
  output.reset();
  commands[2] = saved;

  // Refuse each allocation of a copy. The frozen plan takes over.
  for (deny = 1; deny <= copies; ++deny) {
    attempts = 0;
    trace.clear();
    dirty(deny);
    assert(source.captureDetachedRows(output, true) && !output.canReleasePixels() && attempts > deny);
    assert(noted("Bad") && noted("live-header") == library && !liveHeaders);
    output.reset();
  }
  // Two refusals in one request leave no rows, and the next request succeeds.
  deny = 1;
  denyNext = true;
  attempts = 0;
  assert(!source.captureDetachedRows(output, true) && !output && attempts == 2);
  denyNext = false;
  attempts = 0;
  assert(!source.withPresentationRows(use, nullptr) && attempts == 1);
  deny = 0;
  assert(source.withPresentationRows(use, nullptr));

  labels[ROW] = nullptr;
  assert(!source.withPresentationRows(use, nullptr) && !source.captureDetachedRows(output, true) && !output);
  labels[ROW] = row.c_str();
  for (const char* failure : {"digest", "header"}) {
    scenario = failure;
    const bool refused = library || scenario == "digest";
    assert(source.withPresentationRows(use, nullptr) == !refused && !liveHeaders);
  }
  scenario = "collect";
  assert(!publish(kind) && !renderer.current);
  scenario.clear();
  assert(publish(kind));

  assert(xp_native_reader_list_handoff(slot, nullptr) && NavigationList::held->rebuild(output));
  assert(navigationKind == kind);
  NavigationList::held.reset();
}

// The painter already omitted this header from the plan. Replay omits it too.
static void folder() {
  commands[1].resource = XP_UI_FILE_HEADER_FOLDER;
  commands[3].resource = XP_UI_FILE_FOOTER;
  trace.clear();
  assert(publish(FILES, true) && !noted("Header", 1) && noted("Row"));
  trace.clear();
  assert(renderer.current->withPresentationRows(use, nullptr) && !noted("Header", 1) && noted("Row"));
  assert(renderer.current->captureDetachedRows(output) && !noted("Header", 1));
  output.reset();
  // The other two headers are short and always drawn.
  for (auto resource : {XP_UI_FILE_HEADER_FOLDER + 1, XP_UI_FILE_HEADER_PICKER}) {
    commands[1].resource = resource;
    labels[resource & 0xff] = "Short";
    trace.clear();
    assert(publish(FILES, true) && noted("Short", 1));
    trace.clear();
    assert(renderer.current->withPresentationRows(use, nullptr) && noted("Short", 1));
    // A path that cannot be read again must not become an empty header.
    labels[resource & 0xff] = nullptr;
    assert(!renderer.current->withPresentationRows(use, nullptr) && !renderer.current->captureDetachedRows(output));
  }
}

int main() {
  commands[0].kind = XP_UI_CLEAR;
  for (int i = 1; i < 4; ++i)
    commands[i].kind = XP_UI_TEXT_HANDLE, commands[i].generation = 1, commands[i].resource = ROW;
  labels[ROW] = "Row";
  check(FILES);
  check(LIBRARY);
  labels[ROW] = "Row";
  folder();
}
