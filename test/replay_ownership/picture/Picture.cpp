// Reference events come from the two shipping atomic paths. The ledger owns no screen.
extern "C" void picture_ref(const void*, int, unsigned);
#define PICTURE_SHOWN
#include <xp_page_paint.h>

#include <string>

#include "Harness.h"
#include "native.inc"

extern "C" {
void picture_start();
void picture_end();
void picture_stale();
bool picture_show(void*, bool refuse, bool complete);
void picture_keep(void*);
bool picture_options(void*);
bool picture_choice(void*, int);
void picture_withdraw(void*);
bool p34_flash(PresentationRows*, const PresentationSource*, XpUiRect);
bool xp_screen_restore(uint8_t*);
}

struct List {
  alignas(void*) XpUiCommand commands[8];
};
static List home, root, section, picker;
static int reader, other, strips;
static DetachedRows sleepRows;
static uint8_t saved[792 * 528 / 8];
static bool validTarget = true;
static std::string events;
struct Hold {
  const void* screen;
  std::string name;
  unsigned count;
};
static std::map<const void*, Hold> holds;
static unsigned serial;
static void event(const std::string& text) { events += " " + text; }

extern "C" void picture_new(const void* screen, const void* counter) {
  const auto name = std::to_string(++serial);
  assert(holds.emplace(counter, Hold{screen, name, 1}).second);
  event("new#" + name);
}
extern "C" void picture_ref(const void* counter, int delta, unsigned old) {
  auto& hold = holds.at(counter);
  assert(old && hold.count == old && (delta == 1 || delta == -1));
  hold.count += delta;
  event((delta == 1 ? "+#" : "-#") + hold.name + "=" + std::to_string(hold.count));
}
extern "C" void picture_drop(const void* screen) {
  for (auto it = holds.begin(); it != holds.end(); ++it) {
    if (it->second.screen != screen) continue;
    assert(!it->second.count);
    event("drop#" + it->second.name);
    holds.erase(it);
    return;
  }
  abort();
}

static std::string name(const void* source) {
  if (!source) return "-";
  if (source == &home) return "Home";
  if (source == &root) return "Settings";
  if (source == &section) return "Display";
  if (source == &picker) return "Picker";
  if (source == &renderer.directSource) {
    const auto* owner = renderer.directSource.owner;
    if (!owner) return "ended";
    if (owner == &reader) return "Reader";
    assert(owner == &sleepRows);
    return "Sleep";
  }
  for (const auto& [counter, hold] : holds) {
    if (hold.screen == source && hold.count) return "#" + hold.name;
  }
  abort();
}

static void state(const char* action) {
  const auto* top = xp_native_sleep_displayed();
  auto displayed = name(top);
  if (top == &renderer.directSource)
    displayed = "direct/" + displayed;
  else if (top && displayed[0] == '#')
    displayed = (shownPopup() ? "popup/" : "kept/") + displayed;
  else if (top) {
    assert(top->owner == top);
    displayed = (picture_options(top->owner) ? "options/" : "list/") + displayed;
  }
  printf("%-24s %-16s %-10s %-7s |%s\n", action, displayed.c_str(), name(xp_native_recorded_source()).c_str(),
         name(renderer.navigationOrigin()).c_str(), events.c_str());
  events.clear();
}

extern "C" {
void picture_prepared() { state("prepared"); }
void p34_geometry(size_t* out) {
  const size_t values[] = {792, 528, 99, 480, 48};
  std::copy(values, values + 5, out);
}
uint8_t xp_native_render_target(XpPageTarget* out) {
  *out = {};
  layer_target(&out->glyphs);
  out->glyphs.bufferLen = sizeof(saved);
  out->glyphs.strip = !validTarget;
  return 1;
}
uint8_t* p34_allocate(size_t size) {
  auto* strip = new (std::nothrow) uint8_t[size];
  if (strip) ++strips;
  return strip;
}
void p34_free(uint8_t* data) {
  if (data) --strips;
  delete[] data;
}
void p34_log(const char*, size_t) {}
bool p34_inverted() { return false; }
void p34_delay() {}
void p34_cleanup(uint32_t value) { assert(value == 1); }
bool p34_source(XpDisplaySource* source) { return !source || installs; }
void p34_refresh(uint8_t) {
  // A refresh clears publication. Only a successful redraw or flash can publish it again.
  renderer.publishPresentation(nullptr);
  ++refreshes;
}
void xp_native_screen_seed(const uint8_t* data) { assert(data == saved); }
}

static bool popup(const char* text) {
  return presentTransientPopup(
      renderer, {text, BaseTheme::popupBounds(renderer, text), 0, [](const GfxRenderer&) { p34_refresh(1); }});
}
static bool noBand(void*, PresentationSource::Use use, void* context, DetachedRows*, bool) {
  PresentationRows rows{nullptr, [](void*, uint8_t*, int, int) { return false; }};
  use(context, rows);
  return true;
}
static bool page(void*, PresentationSource::Use use, void* context, DetachedRows* out, bool) {
  return lend(42, use, context, out);
}
static bool screenshot() {
  struct Shot {
    const PresentationSource* source = renderer.displayedSource();
    bool ok = false;
  } shot;
  return shot.source &&
         shot.source->withPresentationRows(
             [](void* raw, PresentationRows& rows) {
               auto& s = *static_cast<Shot*>(raw);
               uint8_t line[99]{};
               s.ok = rows.paintRows(line, 0, 1) && p34_flash(&rows, s.source, {0, 0, 528, 792});
             },
             &shot) &&
         shot.ok;
}
static void show(List& list) { assert(picture_show(&list, false, true)); }
static void start(const char* route) {
  serial = 0;
  picture_start();
  printf("=== %s\n", route);
  puts("action                   displayed/owner  root       origin  | reference events in order");
}
static void end() {
  xp_native_source_publish(nullptr);
  xp_native_screen_keep(nullptr);
  state("end");
  assert(holds.empty() && !strips && !sleepRows);
  picture_end();
}

static void navigation() {
  start("navigation");
  show(home);
  state("Home");
  assert(screenshot());
  state("capture Home");
  show(root);
  state("push Settings");
  picture_withdraw(&home);
  state("old Home withdraws");
  show(section);
  state("push Display");
  assert(screenshot());
  state("capture list");
  assert(picture_choice(&section, 1));
  state("value popup");
  assert(picture_choice(&section, 2));
  state("move value");
  assert(screenshot());
  state("capture options");
  show(section);
  state("cancel value");
  show(picker);
  state("push picker");
  picture_withdraw(&picker);
  state("picker exits");
  show(section);
  state("Back to Display");
  picture_keep(&section);
  state("keep Display");
  picture_withdraw(&section);
  state("release arena");
  assert(popup("Loading"));
  state("popup");
  assert(screenshot());
  state("capture popup");
  assert(popup("Indexing"));
  state("replace popup");
  assert(xp_native_restore_navigation(page));
  state("dismiss popup");
  xp_native_source_publish(nullptr);
  state("first page fails");
  assert(xp_native_restore_navigation(page));
  state("restore origin");
  show(root);
  state("Back to Settings");
  show(home);
  state("Back to Home");
  picture_keep(&home);
  assert(popup("Loading"));
  state("popup over kept Home");
  const auto* origin = OwnedPresentation::from(renderer.navigationOrigin());
  assert(xp_native_screen_release(origin));
  state("release origin early");
  assert(!xp_native_screen_release(origin));
  assert(screenshot());
  state("popup still pins Home");
  end();
}

static bool captureSleep() {
  void* owner = nullptr;
  const DetachedRows::Operations* ops = nullptr;
  if (!xp_native_sleep_capture(false, true, &owner, &ops)) return false;
  sleepRows.adopt(owner, *ops);
  return true;
}
static bool sleepReplay(void* owner, PresentationSource::Use use, void* context, DetachedRows*, bool) {
  if (!owner || !use) return false;
  deliverRows(*static_cast<DetachedRows*>(owner), use, context, nullptr);
  return true;
}
static void readerSleep() {
  start("sleep");
  xp_native_replay_publish(&reader, page);
  state("reader");
  xp_native_source_forget(&other);
  state("wrong owner forgets");
  assert(screenshot());
  state("capture page");
  xp_native_source_forget(&reader);
  state("reader exits");
  show(root);
  state("return to list");
  xp_native_replay_publish(&reader, page);
  state("reader again");
  show(home);
  state("return Home");
  xp_native_source_forget(&reader);
  state("late reader exit");
  assert(captureSleep());
  state("sleep takes rows");
  xp_native_replay_publish(&sleepRows, sleepReplay);
  picture_withdraw(&home);
  state("sleep loan");
  assert(sleepRows.prepare() && sleepRows.band(0, 1));
  state("prepare sleep");
  assert(sleepRows.releasePixels());
  state("release sleep pixels");
  assert(sleepRows.prepare() && sleepRows.band(0, 1));
  state("rebuild sleep");
  assert(xp_screen_redraw(renderer.displayedSource()));
  state("draw sleep underlay");
  xp_native_sleep_unpublish(&sleepRows);
  sleepRows.reset();
  state("end loan");
  assert(xp_screen_restore(saved));
  state("Quick Resume");
  assert(!screenshot());
  assert(popup("Loading"));
  state("popup on white");
  end();
}

// Each trial begins with a known unrelated source. Keep the old addresses only
// for comparison. A successful fallback can legitimately publish a new layer.
struct Before {
  const PresentationSource* top = renderer.displayedSource();
  const PresentationSource* root = renderer.presentationSource();
  const PresentationSource* origin = renderer.navigationOrigin();
  int count = refreshes;
  void unchanged() const {
    assert(renderer.displayedSource() == top && renderer.presentationSource() == root);
    assert(renderer.navigationOrigin() == origin && refreshes == count);
  }
};

static void list() { show(section); }
static void keep() {
  list();
  picture_keep(&section);
}
static void covered() {
  keep();
  assert(popup("Loading"));
}
static void loan() {
  list();
  assert(captureSleep());
}
static void clear() {
  sleepRows.reset();
  xp_native_source_publish(nullptr);
  xp_native_screen_keep(nullptr);
  assert(holds.empty() && !strips);
}

static void refuseEach(const char* label, void (*setup)(), bool (*attempt)()) {
  for (int index = 0;; ++index) {
    serial = 0;
    setup();
    state("ready");
    const Before before;
    allocations = 0;
    refuseAt = index;
    const bool success = attempt();
    refuseAt = -1;
    const bool reached = allocations > index;
    if (!success) {
      assert(reached);
      before.unchanged();
    }
    const std::string action =
        std::string(label) + " " + (reached ? std::to_string(index + 1) : "ok") + (reached && success ? " retry" : "");
    state(action.c_str());
    clear();
    state("release");
    if (!reached) break;
  }
}

static void refusals() {
  start("refusals");
  list();
  const PresentationSource unreadable{&reader, noBand};
  const Before before;
  assert(!xp_screen_redraw(&unreadable));
  before.unchanged();
  state("first band refused");
  assert(!picture_show(&picker, true, true));
  before.unchanged();
  state("list install refused");
  picture_stale();
  before.unchanged();
  state("list fonts changed");
  assert(picture_show(&picker, false, false));
  before.unchanged();
  state("no complete transfer");
  refuseAt = allocations;
  picture_keep(&section);
  refuseAt = -1;
  state("no kept allocation");
  assert(!renderer.displayedSource() && !renderer.navigationOrigin());

  covered();
  state("covered");
  const Before popupBefore;
  for (const bool target : {false, true}) {
    validTarget = target;
    installs = !target;
    assert(!xp_native_restore_navigation(page));
    popupBefore.unchanged();
    state(target ? "redraw install" : "redraw target");
    assert(!screenshot());
    popupBefore.unchanged();
    state(target ? "flash install" : "flash target");
    assert(!xp_screen_restore(saved));
    popupBefore.unchanged();
    state(target ? "resume install" : "resume target");
  }
  assert(!popup("Refused"));
  popupBefore.unchanged();
  state("popup install refused");
  installs = true;
  clear();
  state("release");

  refuseEach("list", list, [] { return picture_show(&picker, false, true); });
  refuseEach("capture reader", [] { xp_native_replay_publish(&reader, page); }, screenshot);
  refuseEach("capture list", list, screenshot);
  refuseEach("value popup", list, [] { return picture_choice(&section, 1); });
  refuseEach(
      "move value",
      [] {
        list();
        assert(picture_choice(&section, 1));
      },
      [] { return picture_choice(&section, 2); });
  refuseEach("popup", keep, [] { return popup("Loading"); });
  refuseEach("update", covered, [] { return popup("Indexing"); });
  refuseEach("capture popup", covered, screenshot);
  refuseEach("restore", covered, [] { return xp_native_restore_navigation(page); });
  refuseEach("sleep copy", list, captureSleep);
  refuseEach("sleep prepare", loan, [] { return sleepRows.prepare(); });
  refuseEach(
      "sleep rebuild",
      [] {
        loan();
        assert(sleepRows.prepare() && sleepRows.releasePixels());
      },
      [] { return sleepRows.prepare(); });
  refuseEach("resume", list, [] { return xp_screen_restore(saved); });
  end();
}

int main() {
  setbuf(stdout, nullptr);
  navigation();
  readerSleep();
  refusals();
}
