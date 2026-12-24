// Flash a border over a shown screen and send a kept screen again, with the retired C++ owner and with Rust.
#include <Memory.h>
#include <PresentationSource.h>
#include <xp_app.h>
#include <xp_ffi.h>
#include <xp_page_paint.h>
#include <xp_ui.h>
#undef NDEBUG
#include <algorithm>
#include <cassert>
#include <cstdio>
#include <cstdlib>
#include <string>
#include <vector>

#define CHECK(ok) ((ok) ? (void)0 : (fprintf(stderr, "%s:%d: %s\n", __FILE__, __LINE__, #ok), abort()))

static std::string trace;
static void note(const char* text, long value = 0) { trace += std::string(text) + " " + std::to_string(value) + "\n"; }
static unsigned digest(const uint8_t* data, size_t size) {
  unsigned hash = 2166136261u;
  for (size_t i = 0; i < size; ++i) hash = (hash ^ data[i]) * 16777619u;
  return hash;
}

// What goes wrong in one run.
enum class Fault { None, Memory, Rows, Install, Transfer, Address, Target, Unread, Count };
static Fault fault;
static int rowsLeft;  // Bands that the rows still give before they fail.
static bool inverted, wantPending, recording;
static int livePages;
static const uint8_t* saved;  // The picture that quick resume saved.

void* operator new[](size_t size, const std::nothrow_t&) noexcept {
  note("strip", long(size));
  if (fault == Fault::Memory) return nullptr;
  auto* data = static_cast<uint8_t*>(malloc(size));
  memset(data, 0xa5, size);
  return data;
}
void operator delete[](void* data) noexcept {
  note("free");
  free(data);
}
void operator delete[](void* data, size_t) noexcept { operator delete[](data); }

class GfxRenderer {
 public:
  enum Orientation { Portrait, LandscapeClockwise, PortraitInverted, LandscapeCounterClockwise };
  Orientation orientation = Portrait;
  mutable const PresentationSource* lastSource = nullptr;
  mutable PresentationSource directSource{};
  mutable OwnedPresentation* navigationOrigin_ = nullptr;
  uint8_t* strip = nullptr;
  int stripY = 0, stripRows = 0;
#include "publication.inc"
  int getScreenWidth() const { return orientation % 2 ? residentpanel::width() : residentpanel::height(); }
  int getScreenHeight() const { return orientation % 2 ? residentpanel::height() : residentpanel::width(); }
  void getOrientedViewableTRBL(int* t, int* r, int* b, int* l) const { *t = 9, *r = 3, *b = 5, *l = 2; }
  void pageTarget(XpPageTarget& out, bool) const {
    out = {};
    const int stride = residentpanel::stride(), height = residentpanel::height();
    out.glyphs = {nullptr,
                  uint32_t(stride * height),
                  residentpanel::width(),
                  height,
                  stride,
                  0,
                  height,
                  {0, 0, getScreenWidth(), getScreenHeight()},
                  uint8_t(orientation),
                  0,
                  0,
                  uint8_t(fault == Fault::Target),
                  0};
  }
  void beginStripTarget(uint8_t* data, int y, int rows) { strip = data, stripY = y, stripRows = rows; }
  void endStripTarget() { strip = nullptr; }
  void drawRect(int x, int y, int w, int h, int width, bool black) const {
    CHECK(strip && black);
    for (int i = 0; i < width; ++i) {
      for (int px = x + i; px < x + w - i; ++px) pixel(px, y + i), pixel(px, y + h - 1 - i);
      for (int py = y + i; py < y + h - i; ++py) pixel(x + i, py), pixel(x + w - 1 - i, py);
    }
  }
  void pixel(int x, int y) const {
    int px, py;
    rotateCoordinates(orientation, x, y, &px, &py, residentpanel::width(), residentpanel::height());
    if (py < stripY || py >= stripY + stripRows) return;
    strip[(py - stripY) * residentpanel::stride() + px / 8] &= ~(0x80 >> px % 8);
  }
#include "rotate.inc"
  void displayBuffer(int kind = 1) const;
} renderer;

// Read a whole picture as the panel driver does: the first band, then the others in order.
struct Display {
  XpDisplaySource* source = nullptr;
  bool pending = false, abandoned = false;
  bool isInverted() const { return inverted; }
  bool setResidentTextSource(XpDisplaySource* next, bool replace = false) {
    if (!next) {
      note("detach");
      source = nullptr;
      return true;
    }
    note(replace ? "replace" : "lend", next->struct_size == sizeof(XpDisplayPlaneSource));
    CHECK(next->scratch && next->capacity == uint32_t(residentpanel::bandBytes()));
    CHECK(next->rows == 80 && next->width == residentpanel::width() && next->paint);
    if (fault == Fault::Install || (pending && !replace)) return false;
    if (pending) note("settle");
    pending = abandoned = false;
    source = next;
    return true;
  }
  void abandonResidentText() {
    note("abandon");
    abandoned = true;
  }
  void cleanupGrayscaleBuffers(const uint8_t* buffer) {
    CHECK(buffer == saved);  // The driver sends these pixels if the source stops.
    note("cleanup");
    if (source) planes(false);
  }
  bool band(int y, int rows, int plane) {
    auto* out = source->scratch;
    // Only the black and white feed checks what the panel asks.
    if (fault == Fault::Address && plane < 0 && y != residentpanel::first()) ++out;
    if (fault == Fault::Transfer && plane < 0 && y == 160) y = residentpanel::height() - 40;
    const auto* planes = reinterpret_cast<XpDisplayPlaneSource*>(source);
    const auto result =
        plane < 0 ? source->paint(source->ctx, out, y, rows) : planes->paint_plane(source->ctx, out, y, rows, plane);
    note("band", y);
    note("result", result);
    if (result == XP_DISPLAY_OK) note("bytes", digest(out, rows * residentpanel::stride()));
    return result == XP_DISPLAY_OK;
  }
  void planes(bool gray) {
    const int height = residentpanel::height(), first = residentpanel::first();
    for (int plane = gray ? 1 : -1; plane < (gray ? 3 : 0); ++plane)
      for (int i = 0; i * 80 < height; ++i) {
        const int y = first ? first - i * 80 : i * 80;
        if (!band(y, std::min(80, height - y), plane)) return;
      }
  }
} display;
void GfxRenderer::displayBuffer(int kind) const {
  publishPresentation(nullptr);
  note("refresh", kind);
  // A driver that reads nothing leaves the first band, with its border, in the strip.
  if (!display.source || (fault == Fault::Unread && kind == 1)) return;
  display.planes(false);
  // Some controllers also ask for the planes of the picture.
  if (kind == 2) display.planes(true);
}
#define LOG_INF(tag, ...)            \
  do {                               \
    char text[80];                   \
    snprintf(text, 80, __VA_ARGS__); \
    note(text);                      \
  } while (0)

#include "components/ResidentImageFrame.h"
//
#include "frame.inc"
namespace retired {
#include "ShownScreen.inc"
}
#include "border.inc"
#include "leaves.inc"

extern "C" {
bool p34_flash(PresentationRows*, const PresentationSource*, XpUiRect);
bool xp_screen_redraw(const PresentationSource*);
bool xp_screen_restore(uint8_t*);
uint8_t* p34_allocate(size_t size) { return new (std::nothrow) uint8_t[size]; }
void p34_free(uint8_t* data) { delete[] data; }
void p34_geometry(size_t* out) {
  const size_t values[] = {size_t(residentpanel::width()), size_t(residentpanel::height()),
                           size_t(residentpanel::stride()), size_t(residentpanel::first()),
                           size_t(residentpanel::firstRows())};
  std::copy(values, values + 5, out);
}
void p34_log(const char* text, size_t size) { note(std::string(text, size).c_str()); }
bool p34_inverted() { return inverted; }
void p34_cleanup(uint32_t value) {
  // Zero would lend the source again: XP_EPUB_RENDER_CLEANUP in RustEpubResources.cpp.
  CHECK(value == 1);
  display.cleanupGrayscaleBuffers(nullptr);
}
bool p34_source(XpDisplaySource* source) { return display.setResidentTextSource(source); }
void p34_refresh(uint8_t kind) { renderer.displayBuffer(kind); }
void p34_delay() { note("delay"); }
uint8_t xp_native_render_target(XpPageTarget* out) {
  renderer.pageTarget(*out, false);
  return 1;
}
void freeink_x3_abandon_band() { display.abandonResidentText(); }
}

// The kinds of screens differ in how they give their rows.
enum Kind { Page, List, Dictionary, Toolbar, Gray, Image, KINDS };
static const char* const NAMES[] = {"page", "list", "dictionary", "toolbar", "gray", "image"};
struct Picture {
  Kind kind;
  uint8_t own[residentpanel::maxStride * 80]{};
  static bool paint(void* raw, uint8_t* out, int first, int rows) {
    auto& self = *static_cast<Picture*>(raw);
    CHECK(livePages == 1 && first >= 0 && rows > 0 && first + rows <= residentpanel::height());
    note("rows", first);
    if (fault == Fault::Rows && rowsLeft-- == 0) return false;
    // Dictionary pages are prepared in whole bands. See the rows of lookup_bands.rs.
    if (self.kind == Dictionary && first % 80) return false;
    auto* pixels = self.kind == List || self.kind == Image ? self.own : out;
    for (int y = 0; y < rows; ++y)
      for (int x = 0; x < residentpanel::stride(); ++x)
        pixels[y * residentpanel::stride() + x] = uint8_t(((first + y) * 31 + x * 7 + self.kind * 59) ^ 0xff);
    if (pixels != out) memcpy(out, pixels, rows * residentpanel::stride());
    return true;
  }
};
static Kind shownKind;
static bool lend(void*, PresentationSource::Use use, void* context, DetachedRows*, bool) {
  if (recording) return false;  // The screen itself refuses.
  Picture picture{shownKind};
  PresentationRows rows{&picture, Picture::paint};
  use(context, rows);
  return true;
}
class Kept final : public OwnedPresentation {
 public:
  Kept() : OwnedPresentation(KIND) { ++livePages; }
  ~Kept() { --livePages; }

 private:
  static bool rows(OwnedPresentation* self, Use use, void* context, DetachedRows* out, bool repeat) {
    return lend(self, use, context, out, repeat);
  }
  static constexpr Operations KIND{rows, destroy<Kept>};
};

struct Shot {
  bool rust, done = false;
};
static void flash(void*, void* frame) {
  renderer.displayBuffer(1);
  p34_delay();
  retired::restore(frame);
  renderer.displayBuffer(2);
}
static std::string run(bool rust, bool screenshot, bool owned) {
  trace.clear();
  const PresentationSource direct{&renderer, lend};
  Kept* kept = owned ? new Kept : nullptr;
  livePages = 1;
  const PresentationSource* source = owned ? kept : &direct;
  renderer.lastSource = nullptr;
  renderer.publishPresentation(source);
  if (kept) kept->release();  // Only the renderer holds it now.
  display.pending = wantPending;
  bool done;
  if (screenshot) {
    Shot shot{rust};
    source->withPresentationRows(
        [](void* raw, PresentationRows& rows) {
          auto& shot = *static_cast<Shot*>(raw);
          const auto* shown = renderer.displayedSource();
          shot.done = shot.rust ? p34_flash(&rows, shown, screenshot::border(renderer))
                                : retired::withFeedback(renderer, shown, &rows, nullptr, flash);
        },
        &shot);
    done = shot.done;
  } else {
    done = rust ? xp_screen_redraw(source) : retired::restorePopupUnderlay(renderer, source);
  }
  note("done", done);
  CHECK(!display.source);
  // A refused frame leaves the old picture and its source. No refresh starts.
  CHECK(done == (trace.find("refresh") != std::string::npos));
  CHECK(renderer.displayedSource() == source && livePages == 1);
  if (done && screenshot) {
    const auto fast = trace.find("refresh 1"), wait = trace.find("delay"), half = trace.find("refresh 2");
    CHECK(fast < wait && wait < half && half != std::string::npos);
  }
  renderer.publishPresentation(nullptr);
  CHECK(livePages == !owned);
  return trace;
}

// The wake lends the saved picture. The panel is upright then: only the render task turns it over.
static std::string wake(bool rust) {
  trace.clear();
  std::vector<uint8_t> pixels(residentpanel::stride() * residentpanel::height());
  for (size_t i = 0; i < pixels.size(); ++i) pixels[i] = uint8_t(i * 7 + i / 251);
  const PresentationSource before{&renderer, lend};
  renderer.publishPresentation(&before);
  saved = pixels.data();
  const bool done = rust ? xp_screen_restore(pixels.data()) : retired::showSaved(pixels.data());
  saved = nullptr;
  note("done", done);
  CHECK(!display.source && trace.find("refresh") == std::string::npos);
  // The first popup lies on white. A refusal changes nothing.
  CHECK(renderer.displayedSource() == (done ? nullptr : &before));
  CHECK(done == (trace.find("cleanup") != std::string::npos));
  const bool refused = fault == Fault::Memory || fault == Fault::Install || fault == Fault::Target;
  CHECK(done != refused);
  renderer.publishPresentation(nullptr);
  return trace;
}

int main() {
  int cases = 0, sent = 0, wakes = 0;
  for (const auto controller : {BoardConfig::DisplayController::UC8253, BoardConfig::DisplayController::SSD1677,
                                BoardConfig::DisplayController::UC8179}) {
    const bool x3 = controller == BoardConfig::DisplayController::UC8253;
    BoardConfig::ACTIVE = {x3 ? 792 : 800, x3 ? 528 : 480, controller};
    for (int kind = 0; kind < KINDS; ++kind)
      for (int variant = 0; variant < 64; ++variant)
        for (int f = 0; f < int(Fault::Count); ++f)
          for (int left = 0; left < (Fault(f) == Fault::Rows ? 9 : 1); ++left) {
            shownKind = Kind(kind);
            renderer.orientation = GfxRenderer::Orientation(variant & 3);
            inverted = variant & 4;
            const bool screenshot = variant & 8, owned = variant & 16;
            wantPending = variant & 32;
            fault = Fault(f);
            std::string results[2];
            for (const bool rust : {false, true}) {
              rowsLeft = left;
              results[rust] = run(rust, screenshot, owned);
            }
            ++cases;
            sent += results[1].find("done 1") != std::string::npos;
            if (results[0] != results[1]) {
              size_t at = 0;
              while (results[0][at] == results[1][at]) ++at;
              at = results[0].rfind('\n', at) + 1;
              fprintf(stderr, "%s, variant %d, fault %d after %d: native\n%.300s\nRust\n%.300s\n", NAMES[kind], variant,
                      f, left, results[0].c_str() + at, results[1].c_str() + at);
              return 1;
            }
          }
  }
  inverted = wantPending = false;
  for (const auto controller : {BoardConfig::DisplayController::UC8253, BoardConfig::DisplayController::UC8179}) {
    const bool x3 = controller == BoardConfig::DisplayController::UC8253;
    BoardConfig::ACTIVE = {x3 ? 792 : 800, x3 ? 528 : 480, controller};
    for (int turn = 0; turn < 4; ++turn)
      for (int f = 0; f < int(Fault::Count); ++f) {
        renderer.orientation = GfxRenderer::Orientation(turn);
        fault = Fault(f);
        const auto native = wake(false), rust = wake(true);
        if (native != rust) {
          fprintf(stderr, "saved picture, orientation %d, fault %d: native\n%s\nRust\n%s\n", turn, f, native.c_str(),
                  rust.c_str());
          return 1;
        }
        ++wakes;
      }
  }
  fault = Fault::None;
  recording = true;
  const PresentationSource refused{&renderer, lend};
  CHECK(!xp_screen_redraw(&refused));
  CHECK(sent > cases / 4 && sent < cases);
  printf("%d equal traces, %d with a picture. %d of a saved picture\n", cases, sent, wakes);
}
