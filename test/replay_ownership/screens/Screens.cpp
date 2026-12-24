// Keep each of the six screens while the next one opens, below the shipping popup.
#include "Harness.h"
using Receipt = ListBandPresentation::Receipt;
using Kind = ListBandPresentation::Popup::Kind;

enum Screen { MENU, CHAPTERS, FILES, LIBRARY, END, HOME };
static const char* const names[] = {"reader menu", "contents", "Files", "Library", "end of book", "Home"};
struct HomeOwner;
extern "C" {
bool close_screen(uint32_t kind, uint32_t number, const void* slot, HomeOwner* home);
HomeOwner* open_home(const void* slot, uint8_t books, bool grid);
void close_home(HomeOwner*);
void end_loading();
static bool bookMoved;
bool moved() { return bookMoved; }
static uint16_t extraCommands;
uint16_t extra() { return extraCommands; }
static int live;
void count(int32_t blocks) { live += blocks; }
const void* shown_source() { return renderer.presentationSource(); }
uint8_t angle() { return renderer.angle; }
void xp_native_sleep_orientation(uint8_t value) { renderer.angle = GfxRenderer::Orientation(value); }
void xp_native_source_forget(void* slot) { renderer.forgetPresentation(static_cast<PresentationSource*>(slot)); }
}

// Every number is one screen, and its operand leaves once.
static std::map<uint32_t, int> destroyed;
extern "C" void gone(uint32_t number) { assert(++destroyed[number] == 1); }

static int layers(const Receipt& receipt) {
  int sum = 0;
  for (const auto& popup : receipt.popups) {
    if (popup.kind == Kind::Message) ++sum;
    if (popup.kind == Kind::SavedOptions) sum += *reinterpret_cast<const uint32_t*>(popup.saved);
    assert(popup.kind != Kind::Options);
  }
  return sum;
}
struct Rebuilt {
  uint32_t number;
  const Receipt* receipt;
};
static int frames;
extern "C" bool lend_frame(uint32_t number, const void* receipt, void** frame) {
  assert(renderer.angle == expectedAngle && !*frame);
  if (!paints) return false;
  ++frames;
  *frame = new Rebuilt{number, static_cast<const Receipt*>(receipt)};
  return true;
}
extern "C" bool lend_rows(uint32_t number, const void* receipt, DetachedRows* out) {
  assert(renderer.angle == expectedAngle);
  return lend(number + layers(*static_cast<const Receipt*>(receipt)), nullptr, nullptr, out);
}
extern "C" bool lend_home(uint32_t number, DetachedRows* out) {
  assert(renderer.angle == expectedAngle);
  return lend(number, nullptr, nullptr, out);
}
extern "C" bool xp_native_reader_list_finish(void* raw, DetachedRows* out) {
  std::unique_ptr<Rebuilt> frame(static_cast<Rebuilt*>(raw));
  --frames;
  return out && lend_rows(frame->number, frame->receipt, out);
}
extern "C" void deliver_rows(DetachedRows* rows, PresentationSource::Use use, void* context, DetachedRows* out) {
  PresentationSource::deliver(*rows, use, context, out);
  rows->~DetachedRows();
}
static int openLabels, nextBooks = 2;
extern "C" int32_t xp_native_next_labels(const char* folder, const char* current, char* labels[3]) {
  assert(!strcmp(folder, "/books") && !strcmp(current, "read.epub"));
  if (bookMoved) return -1;
  for (int i = 0; i < nextBooks; ++i) labels[i] = strdup(i ? "second" : "first");
  openLabels += nextBooks;
  return nextBooks;
}
extern "C" void xp_native_next_label_free(char* label) {
  --openLabels;
  free(label);
}

static bool ignored(void*, PresentationSource::Use, void*, DetachedRows*, bool) { return false; }
static PresentationSource other{&other, ignored};
// The live list, which a popup can lie over before the activity closes.
static bool alive(void*, PresentationSource::Use use, void* context, DetachedRows* out, bool) {
  return lend(200, use, context, out);
}
static uint32_t numbers = 0;

// One activity with its shown list. The slot and the option widget go with it.
struct Activity {
  Screen screen;
  uint32_t number = ++numbers % 40 + 10;
  Receipt* slot = new Receipt{};
  uint32_t* widget = new uint32_t{7};
  HomeOwner* home = nullptr;
  Activity(Screen screen, bool options, uint8_t books = 2, bool grid = false) : screen(screen) {
    slot->source = {slot, alive};
    slot->commands = screen == END ? 9 : 4;
    if (options) {
      slot->popups[0].kind = Kind::Options;
      slot->popups[0].options = reinterpret_cast<const OptionPopup*>(widget);
      slot->popups[1].kind = Kind::Message;
      slot->popups[1].message = "Loading";
    }
    if (screen == HOME) home = open_home(slot, books, grid);
    destroyed.erase(number);
    xp_native_source_publish(&slot->source);
  }
  bool close(int refused = -1) {
    allocations = 0;
    refuseAt = refused;
    const bool paths = close_screen(screen, number, slot, home);
    refuseAt = -1;
    if (home) close_home(home);
    home = nullptr;
    *widget = 0;
    memset(static_cast<void*>(slot), 0xa5, sizeof(*slot));
    delete slot;
    delete widget;
    return paths;
  }
  int pixels() const {
    if (screen == HOME) return 62;
    if (screen != END) return number;
    int sum = 0;
    for (char c : std::string_view("firstsecondHome")) sum += c;
    return 9 + sum % 90;
  }
  bool dead() const { return screen >= END || destroyed[number]; }
};

static int pixel(const PresentationSource* source) {
  int value = -1;
  if (!source) return value;
  const auto before = renderer.angle;
  source->withPresentationRows(
      [](void* out, PresentationRows& rows) {
        uint8_t line[residentpanel::maxStride]{};
        if (rows.paintRows(line, 3, 1)) *static_cast<int*>(out) = line[0];
      },
      &value);
  DetachedRows frozen;
  assert(source->captureDetachedRows(frozen) == (value >= 0));
  if (value >= 0) assert(frozen.prepare() && frozen.band(5, 1)[0] == value);
  assert(renderer.angle == before && !frames && !openLabels);
  return value;
}
static bool popup(const char* text = "Loading") {
  return presentTransientPopup(renderer, {text, BaseTheme::popupBounds(renderer, text), 0, [](const GfxRenderer&) {}});
}
static void ended(const Activity& activity, int before) {
  xp_native_source_publish(&other);
  assert(activity.dead() && !renderer.navigationOrigin());
  end_loading();  // A released Files list is not found any more.
  xp_native_source_publish(nullptr);
  assert(live == before);
}

static void kept(Screen screen, bool options) {
  const int before = live;
  expectedAngle = renderer.angle = GfxRenderer::Landscape;
  Activity activity(screen, options);
  assert(screen != HOME || activity.slot);
  const bool paths = activity.close();
  assert(paths == (screen != HOME));  // Home gives its book paths to the kept screen.
  renderer.angle = GfxRenderer::Portrait;
  assert(renderer.navigationOrigin() && renderer.presentationSource() == renderer.navigationOrigin());
  int shown = activity.pixels() + (options ? 8 : 0);
  assert(!destroyed[activity.number] && pixel(renderer.displayedSource()) == shown);
  // Redraw it under the popup of the next screen, and once more under a second one.
  assert(popup() && pixel(renderer.displayedSource()) == shown + 1);
  if (screen == FILES) {
    end_loading();
    shown += 100;
  }
  assert(popup("A longer message") && pixel(renderer.displayedSource()) == shown + 1);
  assert(popup("Short") && pixel(renderer.displayedSource()) == shown + 2);
  // A source that changed lends no rows, and the popup lies on white.
  paints = false;
  assert(pixel(renderer.navigationOrigin()) == -1);
  paints = true;
  if (screen == END || screen == HOME) {
    bookMoved = true;
    assert(pixel(renderer.navigationOrigin()) == -1);
    bookMoved = false;
  }
  assert(xp_native_restore_navigation(ignored) && pixel(renderer.displayedSource()) == shown);
  expectedAngle = GfxRenderer::Portrait;
  ended(activity, before);
}

// Refuse each allocation of the handoff in turn, with and without a popup over the live list.
static void refused(Screen screen, bool options, bool cover) {
  int refusals = 0;
  for (int index = 0;; ++index) {
    const int before = live;
    Activity activity(screen, options);
    if (cover) assert(popup() && renderer.presentationSource() == &activity.slot->source);
    const bool paths = activity.close(index);
    if (allocations <= index) {
      assert(renderer.navigationOrigin() &&
             pixel(renderer.navigationOrigin()) == activity.pixels() + (options ? 8 : 0));
      ended(activity, before);
      break;
    }
    ++refusals;
    // The memory error of today: nothing is kept, and Home still has its paths.
    assert(paths && !renderer.navigationOrigin() && !renderer.presentationSource());
    assert(activity.dead());
    const bool block = screen < END && index == options;
    assert(!!renderer.displayedSource() == (cover && !block));
    xp_native_source_publish(nullptr);
    assert(live == before);
  }
  assert(refusals == 1 + options + (screen == END));
}

// Another screen is shown. The closing activity leaves it, and the screen kept before, alone.
static void hidden(Screen screen) {
  const int before = live;
  Activity first(screen, false);
  first.close();
  const auto* origin = renderer.navigationOrigin();
  auto* slot = new Receipt{};
  slot->source = {slot, ignored};
  slot->commands = 4;
  HomeOwner* home = screen == HOME ? open_home(slot, 2, false) : nullptr;
  const uint32_t number = first.number + 100;
  destroyed.erase(number);
  allocations = 0;
  refuseAt = 0;  // It asks for no memory either, so a refusal cannot end the other visit.
  close_screen(screen, number, slot, home);
  refuseAt = -1;
  if (home) close_home(home);
  delete slot;
  assert(renderer.navigationOrigin() == origin && renderer.displayedSource() == origin);
  assert(screen >= END || destroyed[number]);
  assert(pixel(origin) == first.pixels());
  ended(first, before);
}

// A next kept screen ends the visit of the one before it.
static void replaced(Screen screen) {
  const int before = live;
  Activity first(screen, screen != HOME);
  first.close();
  Activity second(screen, false);
  assert(first.dead() && !renderer.navigationOrigin());
  second.close();
  assert(pixel(renderer.displayedSource()) == second.pixels());
  ended(second, before);
}

int main() {
  for (Screen screen : {MENU, CHAPTERS, FILES, LIBRARY, END, HOME}) {
    for (bool options : {false, true}) {
      if (options && screen == HOME) continue;  // It opens no dialog.
      kept(screen, options);
      for (bool cover : {false, true}) refused(screen, options, cover);
    }
    hidden(screen);
    replaced(screen);
    printf("Kept %s: passed\n", names[screen]);
  }
  // Home has no copy of the covers of a grid or of a longer list. It is kept without rows.
  for (bool grid : {false, true}) {
    const int before = live;
    Activity activity(HOME, false, grid ? 2 : 4, grid);
    assert(activity.close() && renderer.navigationOrigin() && pixel(renderer.navigationOrigin()) == -1);
    ended(activity, before);
  }
  {
    const int before = live;
    extraCommands = 1;
    Activity activity(HOME, false);
    extraCommands = 0;
    activity.close();
    assert(pixel(renderer.navigationOrigin()) == -1);  // Another length is another Home.
    ended(activity, before);
  }
  // An end page without next books. A folder that cannot be read must not look like one.
  nextBooks = 0;
  for (uint16_t commands : {6, 7}) {
    const int before = live;
    Activity activity(END, false);
    activity.slot->commands = commands;
    activity.close();
    const auto* origin = renderer.navigationOrigin();
    assert(pixel(origin) == (commands == 6 ? 6 : -1));  // Another length is another page.
    bookMoved = true;
    assert(pixel(origin) == -1);
    bookMoved = false;
    ended(activity, before);
  }
}
