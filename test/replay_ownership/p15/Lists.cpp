#include "Native.h"

// These screens never reach a Library leaf.
bool describeLibraryLeaf(const XpUiCommand&, const char*, SleepListLeaf&) { return false; }
bool freezeLibraryHeader(ListBandPresentation&, const XpUiCommand&, XpUiRect, const char*, XpLibraryHeader&) {
  abort();
}

extern "C" void complete(void*, uint8_t, bool, bool, uint16_t, const XpUiCommand*, const char**, const uint8_t*);
static const uint8_t service = 7;

// The combined commands live only for this call, as in the reader command arena.
static unsigned rebuilds;
extern "C" void* underlay(const void* owner, uint16_t count, void* delivery) {
  assert(owner == labels);
  if (count != 2) return nullptr;
  ++rebuilds;
  XpUiCommand arena[4];
  std::copy(std::begin(commands), std::end(commands), arena);
  XpUiScene scene{arena, nullptr, nullptr, 1, 4};
  auto args = resources(XP_UI_READER_MENU, nullptr);
  args.delivery = delivery;
  args.overlay_count = count;
  const bool ready = deliverReaderList(scene, {}, args);
  memset(arena, 0xa5, sizeof(arena));
  return ready ? &rebuilds : nullptr;
}

static bool publish(uint8_t kind, bool percent, bool empty) {
  renderer.current = nullptr;
  memset(slot, 0xa5, sizeof(slot));
  XpUiScene scene{commands, nullptr, nullptr, 1, 4};
  ListBandPresentation frame(renderer, scene);
  auto args = resources(kind, slot);
  args.flags = empty;
  args.overlay_count = percent ? 2 : 0;
  if (!prepareReaderList(frame, scene, {}, args)) return false;
  complete(slot, kind, percent, empty, percent ? 2 : 4, commands, labels, &service);
  renderer.current = reinterpret_cast<PresentationSource*>(slot);
  return true;
}

static void check(uint8_t kind, bool percent, bool empty) {
  deny = attempts = 0;
  scenario.clear();
  labels[1] = "Header";
  std::string row = "Row";
  labels[2] = row.c_str();
  assert(publish(kind, percent, empty));
  const auto& source = *renderer.current;
  assert(source.owner == slot && source.replay == stored());
  refuse(source);

  // A live visit resolves the labels again, in the painted order.
  trace.clear();
  assert(source.withPresentationRows(use, nullptr));
  assert(noted("Header", 1) && noted("Row") && noted("Back") && noted("visit"));
  assert(noted(empty ? "" : kind == XP_UI_READER_END ? "Open" : "Select"));
  assert(noted("space", percent ? 3 : 1) == (kind == XP_UI_READER_MENU));
  assert(noted("bookmarks") == (kind == XP_UI_READER_BOOKMARKS));
  assert(noted("theme rect") == (kind == XP_UI_READER_MENU || kind == XP_UI_READER_CHAPTERS));
  row = "New";
  labels[2] = row.c_str();
  trace.clear();
  assert(source.withPresentationRows(use, nullptr) && noted("New") && !noted("Row"));

  // One frozen plan has no operands to rebuild from.
  assert(source.captureDetachedRows(output) && !output.canReleasePixels());
  output.reset();

  // The repeatable copy owns its commands and strings.
  attempts = 0;
  assert(source.captureDetachedRows(output, true) && output.canReleasePixels());
  const int copies = attempts;
  assert(copies > 1 && output.releasePixels());
  row = "Bad";
  const auto saved = commands[2];
  commands[2].kind = 0xff;
  trace.clear();
  assert(output.prepare() && noted("New") && !noted("Bad"));
  output.reset();
  commands[2] = saved;

  // Any refused repeatable copy becomes one frozen plan, never an empty result.
  for (deny = 1; deny <= copies; ++deny) {
    attempts = 0;
    trace.clear();
    assert(source.captureDetachedRows(output, true));
    assert(!output.canReleasePixels() && attempts > deny && noted("Bad"));
    output.reset();
  }
  // Neither form fits.
  deny = 1;
  attempts = 0;
  assert(!source.withPresentationRows(use, nullptr));
  attempts = 0;
  assert(!source.captureDetachedRows(output));
  deny = 0;
  labels[2] = nullptr;
  assert(!source.withPresentationRows(use, nullptr) && !source.captureDetachedRows(output, true) && !output);
  labels[2] = row.c_str();
  scenario = "digest";
  assert(!source.withPresentationRows(use, nullptr) && !source.captureDetachedRows(output));
  scenario.clear();

  // Native navigation reads the receipt and the kind of the same record.
  assert(!xp_native_reader_list_handoff(commands, nullptr));
  assert(xp_native_reader_list_handoff(slot, nullptr) && NavigationList::held->rebuild(output));
  assert(navigationKind == kind);
  NavigationList::held.reset();
}

int main() {
  commands[0].kind = XP_UI_CLEAR;
  for (int i = 1; i < 4; ++i)
    commands[i].kind = XP_UI_TEXT_HANDLE, commands[i].generation = 1, commands[i].resource = i;
  commands[1].resource = XP_UI_READER_HEADER;
  commands[3].resource = XP_UI_READER_FOOTER;
  for (uint8_t kind :
       {XP_UI_READER_MENU, XP_UI_READER_CHAPTERS, XP_UI_READER_BOOKMARKS, XP_UI_READER_CLIPPINGS, XP_UI_READER_END})
    check(kind, false, false);
  check(XP_UI_READER_BOOKMARKS, false, true);
  assert(!rebuilds);
  check(XP_UI_READER_MENU, true, false);
  assert(rebuilds);
  // A count outside the rebuilt overlay is refused before any row is lent.
  complete(slot, XP_UI_READER_MENU, true, false, 3, nullptr, labels, &service);
  assert(!renderer.current->withPresentationRows(use, nullptr));
  scenario = "collect";
  assert(!publish(XP_UI_READER_MENU, false, false) && !renderer.current);
}
